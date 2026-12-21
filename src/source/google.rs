//! Google Sheets, through a service account the merchant shares a spreadsheet with as
//! an editor. Only fixed Google origins are called, and only with IDs, never URLs from
//! a merchant.
use super::{
    Change, Download, Failure, File, Fut, Source,
    sheet::{self, Cell, Tab},
};
use crate::media::valid_drive_id;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Mutex;
use zeroize::Zeroizing;

const SHEETS: &str = "https://sheets.googleapis.com/v4/spreadsheets";
const DRIVE: &str = "https://www.googleapis.com/drive/v3/files";
/// What the service account may do: edit the spreadsheets shared with it, and read the
/// Drive files shared with it (to stream the media a sheet points at).
const SCOPE: &str =
    "https://www.googleapis.com/auth/spreadsheets https://www.googleapis.com/auth/drive.readonly";
/// Most tabs a source may have.
const TABS: usize = 30;

#[derive(Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
}
pub struct Google {
    email: String,
    key: jsonwebtoken::EncodingKey,
    http: reqwest::Client,
    /// For streaming Drive files, which take longer than any other call: no deadline on
    /// the whole transfer, only on connecting and on each wait for more bytes.
    media: reqwest::Client,
    /// The current access token and when it expires.
    token: Mutex<Option<(Zeroizing<String>, i64)>>,
}
#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    scope: &'a str,
    aud: &'a str,
    iat: i64,
    exp: i64,
}
impl Google {
    pub fn load(path: &str, http: reqwest::Client) -> anyhow::Result<Self> {
        let raw = Zeroizing::new(std::fs::read_to_string(path)?);
        let mut account: ServiceAccount = serde_json::from_str(&raw)?;
        let key = jsonwebtoken::EncodingKey::from_rsa_pem(account.private_key.as_bytes())?;
        use zeroize::Zeroize;
        account.private_key.zeroize();
        Ok(Self {
            email: account.client_email,
            key,
            http,
            media: reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .read_timeout(std::time::Duration::from_secs(30))
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            token: Mutex::new(None),
        })
    }
    /// An access token, reused until a minute before it expires.
    async fn token(&self) -> anyhow::Result<Zeroizing<String>> {
        let now = crate::time::now();
        if let Some((token, expires)) = &*self.token.lock().map_err(|_| Failure::Unavailable)?
            && *expires > now + 60
        {
            return Ok(token.clone());
        }
        let claims = Claims {
            iss: &self.email,
            scope: SCOPE,
            aud: "https://oauth2.googleapis.com/token",
            iat: now,
            exp: now + 3600,
        };
        let assertion = Zeroizing::new(jsonwebtoken::encode(
            &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
            &claims,
            &self.key,
        )?);
        let v = crate::fetch::json(
            self.http
                .post("https://oauth2.googleapis.com/token")
                .form(&[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                    ("assertion", &*assertion),
                ])
                .send()
                .await?
                .error_for_status()?,
        )
        .await?;
        let token = Zeroizing::new(
            v["access_token"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("Google authorization failed"))?
                .to_string(),
        );
        let expires = now + v["expires_in"].as_i64().unwrap_or(3600).min(3600);
        *self.token.lock().map_err(|_| Failure::Unavailable)? = Some((token.clone(), expires));
        Ok(token)
    }
    /// A Sheets or Drive API call. Access errors become [`Failure`]s.
    async fn call(&self, request: reqwest::RequestBuilder, write: bool) -> anyhow::Result<Value> {
        let token = self.token().await.map_err(|_| Failure::Unavailable)?;
        let response = request
            .bearer_auth(&*token)
            .send()
            .await
            .map_err(|_| Failure::Unavailable)?;
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            return crate::fetch::json(response)
                .await
                .map_err(|_| Failure::Unavailable.into());
        }
        // Google's own explanation, for the operator. It never holds credentials.
        let reason = crate::fetch::json(response)
            .await
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or_default();
        tracing::warn!(status, reason = %reason.chars().take(300).collect::<String>(), "Google request failed");
        Err(match status {
            403 if write => Failure::ReadOnly,
            403 | 404 => Failure::Unreachable,
            _ => Failure::Unavailable,
        }
        .into())
    }
    async fn tabs(&self, id: &str) -> anyhow::Result<Vec<Tab>> {
        let meta = self
            .call(
                self.http
                    .get(format!("{SHEETS}/{id}"))
                    .query(&[("fields", "sheets.properties(sheetId,title)")]),
                false,
            )
            .await?;
        let mut tabs: Vec<Tab> = meta["sheets"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("missing tabs"))?
            .iter()
            .map(|t| {
                let p = &t["properties"];
                Some(Tab {
                    // Google leaves out a zero ID.
                    id: p["sheetId"].as_i64().unwrap_or(0),
                    title: p["title"].as_str()?.to_string(),
                    rows: Vec::new(),
                })
            })
            .collect::<Option<_>>()
            .ok_or_else(|| anyhow::anyhow!("missing tab identity"))?;
        anyhow::ensure!(tabs.len() <= TABS, "more than {TABS} tabs");
        let filters: Vec<Value> = tabs
            .iter()
            .map(|t| {
                json!({"gridRange": {
                    "sheetId": t.id, "startRowIndex": 0, "endRowIndex": sheet::ROWS,
                    "startColumnIndex": 0, "endColumnIndex": sheet::COLUMNS
                }})
            })
            .collect();
        let values = self.values(id, filters).await?;
        for matched in values["valueRanges"].as_array().into_iter().flatten() {
            let tab = matched["dataFilters"][0]["gridRange"]["sheetId"]
                .as_i64()
                .unwrap_or(0);
            if let Some(t) = tabs.iter_mut().find(|t| t.id == tab) {
                t.rows = grid(&matched["valueRange"]["values"]);
            }
        }
        Ok(tabs)
    }
    /// The values of `filters`' ranges. Dates are their serial numbers (days since
    /// 1899-12-30), whatever the sheet's locale shows.
    async fn values(&self, id: &str, filters: Vec<Value>) -> anyhow::Result<Value> {
        self.call(
            self.http
                .post(format!("{SHEETS}/{id}/values:batchGetByDataFilter"))
                .json(&json!({
                    "dataFilters": filters, "valueRenderOption": "UNFORMATTED_VALUE",
                    "dateTimeRenderOption": "SERIAL_NUMBER"
                })),
            false,
        )
        .await
    }
}
impl Source for Google {
    fn kind(&self) -> &'static str {
        "google"
    }
    /// A spreadsheet link (`…/spreadsheets/d/<ID>/…`) or the bare ID.
    fn id(&self, input: &str) -> Option<String> {
        let input = input.trim();
        let id = match input.split_once("/spreadsheets/d/") {
            Some((prefix, rest)) => {
                let u = url::Url::parse(input).ok()?;
                (u.scheme() == "https"
                    && u.host_str() == Some("docs.google.com")
                    && prefix == "https://docs.google.com")
                    .then_some(())?;
                rest.split(['/', '?', '#']).next()?
            }
            None => input,
        };
        ((20..=100).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .then(|| id.to_string())
    }
    fn account(&self) -> &str {
        &self.email
    }
    fn read<'a>(&'a self, id: &'a str) -> Fut<'a, Vec<Tab>> {
        Box::pin(self.tabs(id))
    }
    fn rows<'a>(
        &'a self,
        id: &'a str,
        tab: i64,
        start: usize,
        count: usize,
    ) -> Fut<'a, Vec<Vec<String>>> {
        Box::pin(async move {
            let filter = json!({"gridRange": {
                "sheetId": tab, "startRowIndex": start, "endRowIndex": start + count,
                "startColumnIndex": 0, "endColumnIndex": sheet::COLUMNS
            }});
            let values = self.values(id, vec![filter]).await?;
            Ok(grid(&values["valueRanges"][0]["valueRange"]["values"]))
        })
    }
    fn apply<'a>(&'a self, id: &'a str, changes: &'a [Change]) -> Fut<'a, ()> {
        Box::pin(async move {
            let requests: Vec<Value> = changes.iter().flat_map(requests).collect();
            self.call(
                self.http
                    .post(format!("{SHEETS}/{id}:batchUpdate"))
                    .json(&json!({ "requests": requests })),
                true,
            )
            .await?;
            Ok(())
        })
    }
    fn file<'a>(&'a self, id: &'a str) -> Fut<'a, File> {
        Box::pin(async move {
            // Only IDs go into the address, never anything a merchant wrote as a URL.
            anyhow::ensure!(valid_drive_id(id), Failure::Unreachable);
            let meta = self
                .call(
                    self.http
                        .get(format!("{DRIVE}/{id}"))
                        .query(&[("fields", "mimeType,name"), ("supportsAllDrives", "true")]),
                    false,
                )
                .await?;
            Ok(File {
                mime: meta["mimeType"].as_str().unwrap_or_default().into(),
                name: meta["name"].as_str().unwrap_or_default().into(),
            })
        })
    }
    fn download<'a>(&'a self, id: &'a str, range: Option<&'a str>) -> Fut<'a, Download> {
        Box::pin(async move {
            anyhow::ensure!(valid_drive_id(id), Failure::Unreachable);
            let token = self.token().await.map_err(|_| Failure::Unavailable)?;
            let mut request = self
                .media
                .get(format!("{DRIVE}/{id}"))
                .query(&[("alt", "media"), ("supportsAllDrives", "true")])
                .bearer_auth(&*token);
            if let Some(range) = range {
                request = request.header("range", range);
            }
            let response = request.send().await.map_err(|_| Failure::Unavailable)?;
            let status = response.status().as_u16();
            if !matches!(status, 200 | 206 | 416) {
                tracing::warn!(status, "Google Drive download failed");
                return Err(match status {
                    403 | 404 => Failure::Unreachable,
                    _ => Failure::Unavailable,
                }
                .into());
            }
            let header = |name: &str| {
                response
                    .headers()
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string)
            };
            Ok(Download {
                status,
                content_type: header("content-type").unwrap_or_default(),
                length: response.content_length(),
                range: header("content-range"),
                body: axum::body::Body::from_stream(response.bytes_stream()),
            })
        })
    }
}

fn grid(values: &Value) -> Vec<Vec<String>> {
    values
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            r.as_array()
                .into_iter()
                .flatten()
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    Value::Bool(b) => b.to_string(),
                    _ => String::new(),
                })
                .collect()
        })
        .collect()
}

/// A cell as Sheets takes it. Text is never read as a formula.
fn cell(cell: &Cell) -> Value {
    match cell {
        Cell::Header(s) => json!({
            "userEnteredValue": {"stringValue": s},
            "userEnteredFormat": {"textFormat": {"bold": true}}
        }),
        Cell::Text(s) => json!({"userEnteredValue": {"stringValue": s}}),
        Cell::Number(n) => json!({"userEnteredValue": {"numberValue": n}}),
        // Sheets counts days from 1899-12-30. Unix time starts 25569 days later.
        Cell::Date(t) => json!({
            "userEnteredValue": {"numberValue": *t as f64 / 86400.0 + 25569.0},
            "userEnteredFormat": {"numberFormat": {"type": "DATE_TIME", "pattern": "yyyy-mm-dd hh:mm"}}
        }),
        Cell::Formula(f) => json!({"userEnteredValue": {"formulaValue": f}}),
        Cell::Check(b) => json!({
            "userEnteredValue": {"boolValue": b},
            "dataValidation": {"condition": {"type": "BOOLEAN"}}
        }),
    }
}
fn rows(rows: &[Vec<Cell>]) -> Value {
    rows.iter()
        .map(|r| json!({"values": r.iter().map(cell).collect::<Vec<_>>()}))
        .collect()
}
const FIELDS: &str = "userEnteredValue,userEnteredFormat(numberFormat,textFormat),dataValidation";

fn requests(change: &Change) -> Vec<Value> {
    match change {
        Change::Add { tab, title } => vec![json!({"addSheet": {"properties": {
            "sheetId": tab, "title": title, "gridProperties": {"frozenRowCount": 1}
        }}})],
        Change::Rename { tab, title } => vec![json!({"updateSheetProperties": {
            "properties": {"sheetId": tab, "title": title, "gridProperties": {"frozenRowCount": 1}},
            "fields": "title,gridProperties.frozenRowCount"
        }})],
        Change::Write {
            tab,
            row,
            column,
            rows: values,
        } => vec![json!({"updateCells": {
            "start": {"sheetId": tab, "rowIndex": row, "columnIndex": column},
            "rows": rows(values), "fields": FIELDS
        }})],
        Change::Append { tab, rows: values } => vec![json!({"appendCells": {
            "sheetId": tab, "rows": rows(values), "fields": FIELDS
        }})],
        Change::Stats {
            tab,
            history,
            catalog,
            access,
        } => stats(*tab, history, catalog.as_deref(), access.as_deref()),
        Change::Mark { store } => vec![json!({"createDeveloperMetadata": {"developerMetadata": {
            "metadataKey": "stortop", "metadataValue": store,
            "location": {"spreadsheet": true}, "visibility": "PROJECT"
        }}})],
    }
}

/// A tab title quoted for a formula: `'It''s'`.
fn quoted(title: &str) -> String {
    format!("'{}'", title.replace('\'', "''"))
}

/// What is left of each Catalog product: its Stock less what is taken. A product sold
/// for good takes the units History lists as delivered. One with a period (`Access`
/// is `1 month`, say) takes a unit per key whose access hasn't ended, from the Access
/// tab. Stor never writes the merchant's Stock cell; this table follows it, every sale
/// and every change to Access. It reads the Catalog's SKU, Stock and Access by column
/// (A, E and F, see [`sheet::CATALOG`]): the columns added after Access don't move them.
fn stock_left(history: &str, catalog: &str, access: Option<&str>) -> String {
    let (h, c) = (quoted(history), quoted(catalog));
    let sold = format!("SUMIFS({h}!E2:E,{h}!C2:C,s,{h}!I2:I,\"delivered\")");
    let taken = match access {
        // `a` is the product's Access cell, `t` the Access tab.
        Some(access) => {
            let t = quoted(access);
            format!(
                "IF(OR(a=\"\",LOWER(a)=\"lifetime\"),{sold},\
                 IFERROR(ROWS(UNIQUE(FILTER({t}!A2:A,{t}!B2:B=s,{t}!F2:F<>TRUE,\
                 ({t}!E2:E=\"\")+({t}!E2:E>NOW())))),0))"
            )
        }
        None => sold,
    };
    format!(
        "=LET(sku,FILTER({c}!A2:A,{c}!A2:A<>\"\"),stock,FILTER({c}!E2:E,{c}!A2:A<>\"\"),\
         access,FILTER({c}!F2:F,{c}!A2:A<>\"\"),\
         taken,MAP(sku,access,LAMBDA(s,a,{taken})),\
         VSTACK({{\"SKU\",\"Stock\",\"Taken\",\"Left\"}},HSTACK(sku,stock,taken,ARRAYFORMULA(stock-taken))))"
    )
}

/// Four summaries of the History tab, as formulas (they follow every new sale), each
/// with its chart beside the tables: sales per day, by token, by network, and the
/// products sold most. With the Catalog tab's title, a fifth table: the stock left.
fn stats(tab: i64, history: &str, catalog: Option<&str>, access: Option<&str>) -> Vec<Value> {
    // Date to Transaction (A to J). The Answers column after them is for the merchant.
    // An order left for review (Status `manual review`) is no sale yet (when it is paid a
    // row of its own says so), and a stray payment (Status `stray payment`) is none at all.
    let source = format!("{}!A2:J", quoted(history));
    let query = |select: &str| Cell::Formula(format!("=QUERY({source},\"{select}\",0)"));
    let tables = [
        (
            0,
            "Sales per day",
            "select toDate(A), count(B) where A is not null and I <> 'manual review' and I <> 'stray payment' group by toDate(A) label toDate(A) 'Day', count(B) 'Sales'",
        ),
        (
            3,
            "Sales by token",
            "select G, count(B), sum(F) where G is not null and I <> 'manual review' and I <> 'stray payment' group by G label G 'Token', count(B) 'Sales', sum(F) 'Amount'",
        ),
        (
            7,
            "Sales by network",
            "select H, count(B) where H is not null and I <> 'manual review' and I <> 'stray payment' group by H label H 'Network', count(B) 'Sales'",
        ),
        (
            10,
            "Top products",
            "select D, sum(E) where D is not null and I <> 'manual review' and I <> 'stray payment' group by D order by sum(E) desc limit 10 label D 'Product', sum(E) 'Sold'",
        ),
    ];
    let mut out = Vec::new();
    for (column, title, select) in tables {
        out.extend(requests(&Change::Write {
            tab,
            row: 0,
            column,
            rows: vec![vec![Cell::Header(title.into())], vec![query(select)]],
        }));
    }
    // The charts go right of the tables.
    let mut charts_at = 13;
    if let Some(catalog) = catalog {
        out.extend(requests(&Change::Write {
            tab,
            row: 0,
            column: 13,
            rows: vec![
                vec![Cell::Header("Stock left".into())],
                vec![Cell::Formula(stock_left(history, catalog, access))],
            ],
        }));
        charts_at = 18;
    }
    let range = |column: usize| {
        json!({"sources": [{
            "sheetId": tab, "startRowIndex": 2, "endRowIndex": 1000,
            "startColumnIndex": column, "endColumnIndex": column + 1
        }]})
    };
    let position = |index: usize| {
        json!({"overlayPosition": {
            "anchorCell": {"sheetId": tab, "rowIndex": index * 18, "columnIndex": charts_at},
            "widthPixels": 520, "heightPixels": 320
        }})
    };
    let basic = |kind: &str, axis: &str, column: usize| {
        json!({"chartType": kind, "legendPosition": "NO_LEGEND", "headerCount": 0,
            "domains": [{"domain": {"sourceRange": range(column)}}],
            "series": [{"series": {"sourceRange": range(column + 1)}, "targetAxis": axis}]})
    };
    let pie = |column: usize| {
        json!({"legendPosition": "RIGHT_LEGEND",
            "domain": {"sourceRange": range(column)}, "series": {"sourceRange": range(column + 1)}})
    };
    let charts = [
        (
            "Sales per day",
            json!({"basicChart": basic("COLUMN", "LEFT_AXIS", 0)}),
        ),
        ("Sales by token", json!({"pieChart": pie(3)})),
        ("Sales by network", json!({"pieChart": pie(7)})),
        (
            "Top products",
            json!({"basicChart": basic("BAR", "BOTTOM_AXIS", 10)}),
        ),
    ];
    for (index, (title, spec)) in charts.into_iter().enumerate() {
        let mut spec = spec;
        spec["title"] = json!(title);
        out.push(json!({"addChart": {"chart": {"spec": spec, "position": position(index)}}}));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_come_from_links_or_bare_ids_only() {
        let google = Google {
            email: String::new(),
            key: jsonwebtoken::EncodingKey::from_secret(b"unused").expect("a non-empty secret"),
            http: reqwest::Client::new(),
            media: reqwest::Client::new(),
            token: Mutex::new(None),
        };
        let id = "1bEHabcdefghijklmnopqrstuvwxyzB88g";
        for input in [
            format!("https://docs.google.com/spreadsheets/d/{id}/edit?gid=0#gid=0"),
            format!("https://docs.google.com/spreadsheets/d/{id}"),
            format!(" {id} "),
        ] {
            assert_eq!(google.id(&input).as_deref(), Some(id), "{input}");
        }
        for input in [
            format!("http://docs.google.com/spreadsheets/d/{id}/edit"),
            format!("https://evil.example/spreadsheets/d/{id}/edit"),
            format!("https://docs.google.com.evil.example/spreadsheets/d/{id}"),
            "short".into(),
            format!("{id}/../x"),
        ] {
            assert_eq!(google.id(&input), None, "{input}");
        }
    }
    #[test]
    fn the_service_account_may_edit_sheets_and_read_drive() {
        let scopes: Vec<&str> = SCOPE.split(' ').collect();
        assert_eq!(
            scopes,
            [
                "https://www.googleapis.com/auth/spreadsheets",
                "https://www.googleapis.com/auth/drive.readonly"
            ]
        );
    }
    #[test]
    fn written_text_is_never_a_formula_and_dates_are_serial_days() {
        assert_eq!(
            cell(&Cell::Text("=IMPORTXML(\"x\")".into()))["userEnteredValue"],
            json!({"stringValue": "=IMPORTXML(\"x\")"})
        );
        assert_eq!(
            cell(&Cell::Date(0))["userEnteredValue"]["numberValue"],
            json!(25569.0)
        );
        // A checkbox is a boolean the sheet shows as one, and its validation is written.
        let check = cell(&Cell::Check(false));
        assert_eq!(check["userEnteredValue"], json!({"boolValue": false}));
        assert_eq!(check["dataValidation"]["condition"]["type"], "BOOLEAN");
        assert!(FIELDS.contains("dataValidation"));
    }
    #[test]
    fn stats_quote_the_history_title_and_add_four_charts() {
        let requests = stats(7, "Sales 'log'", None, None);
        let charts = requests
            .iter()
            .filter(|r| r.get("addChart").is_some())
            .count();
        assert_eq!(charts, 4);
        let text = serde_json::to_string(&requests).unwrap();
        // An order left for review and a stray payment are no sale in any of the four tables.
        assert_eq!(
            text.matches("I <> 'manual review' and I <> 'stray payment'")
                .count(),
            4
        );
        assert!(text.contains("'Sales ''log'''!A2:J"));
        assert!(!text.contains("Stock left"));
    }
    #[test]
    fn stats_list_the_stock_left_beside_the_sales_when_the_catalog_is_known() {
        let requests = stats(7, "History", Some("Shop's catalog"), Some("Access"));
        let text = serde_json::to_string(&requests).unwrap();
        assert!(text.contains("Stock left"));
        let formula = stock_left("History", "Shop's catalog", Some("Access"));
        assert!(formula.starts_with("=LET(sku,FILTER('Shop''s catalog'!A2:A,"));
        // Sold for good: the units delivered. With a period: the keys holding it, not
        // revoked and not ended, from the Access tab.
        assert!(
            formula
                .contains("SUMIFS('History'!E2:E,'History'!C2:C,s,'History'!I2:I,\"delivered\")")
        );
        assert!(formula.contains("access,FILTER('Shop''s catalog'!F2:F,"));
        // The columns the formula names are those of the Catalog's header: the ones added
        // after Access (From, Until, Ask, Images, Delivery) leave them where they were.
        assert!(formula.contains("stock,FILTER('Shop''s catalog'!E2:E,"));
        assert_eq!(
            (sheet::CATALOG[0], sheet::CATALOG[4], sheet::CATALOG[5]),
            ("SKU", "Stock", "Access")
        );
        assert!(
            formula.contains("UNIQUE(FILTER('Access'!A2:A,'Access'!B2:B=s,'Access'!F2:F<>TRUE,")
        );
        assert!(formula.contains("'Access'!E2:E>NOW()"));
        assert!(formula.ends_with("HSTACK(sku,stock,taken,ARRAYFORMULA(stock-taken))))"));
        // Without an Access tab every product counts what History delivered.
        assert!(!stock_left("History", "Catalog", None).contains("NOW()"));
        // The charts move right of the fifth table.
        let anchors: Vec<i64> = requests
            .iter()
            .filter_map(|r| {
                r["addChart"]["chart"]["position"]["overlayPosition"]["anchorCell"]["columnIndex"]
                    .as_i64()
            })
            .collect();
        assert_eq!(anchors, vec![18; 4]);
    }
}
