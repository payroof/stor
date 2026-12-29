//! Google Sheets, through a service account the merchant shares a spreadsheet with as
//! an editor. Only fixed Google origins are called, and only with IDs, never URLs from
//! a merchant.
use super::{
    Change, Download, Failure, File, Fut, Source,
    sheet::{self, Area, By, Cell, Input, Role, Tab},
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
/// Most bytes of one answer: a page of a tab, whose cells hold whole posts.
const ANSWER_MAX: usize = 32 * 1024 * 1024;
/// Most tabs a source may have: Stor's own, and one for each map.
const TABS: usize = 60;
/// Columns of a tab Stor adds. A merchant may add more, up to [`sheet::COLUMNS`] are read.
const GRID_COLUMNS: usize = 40;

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
            return crate::fetch::json_up_to(response, ANSWER_MAX)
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
                    .query(&[("fields", "sheets(properties(sheetId,title),merges)")]),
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
                    merges: t["merges"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(area)
                        .collect(),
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

/// A merged range. Google leaves out an index that is zero.
fn area(range: &Value) -> Area {
    let index = |name: &str| range[name].as_u64().unwrap_or(0) as usize;
    let (row, column) = (index("startRowIndex"), index("startColumnIndex"));
    Area {
        row,
        column,
        height: index("endRowIndex").saturating_sub(row).max(1),
        width: index("endColumnIndex").saturating_sub(column).max(1),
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
        Cell::Empty => json!({}),
    }
}
fn rows(rows: &[Vec<Cell>]) -> Value {
    rows.iter()
        .map(|r| json!({"values": r.iter().map(cell).collect::<Vec<_>>()}))
        .collect()
}
/// What a write of `rows` touches: values, and only what else its cells say. A merchant's
/// own formats stay where Stor writes plain text.
fn fields(rows: &[Vec<Cell>]) -> String {
    let any = |is: fn(&Cell) -> bool| rows.iter().flatten().any(is);
    let mut fields = vec!["userEnteredValue"];
    if any(|c| matches!(c, Cell::Date(_))) {
        fields.push("userEnteredFormat.numberFormat");
    }
    if any(|c| matches!(c, Cell::Header(_))) {
        fields.push("userEnteredFormat.textFormat");
    }
    if any(|c| matches!(c, Cell::Check(_))) {
        fields.push("dataValidation");
    }
    fields.join(",")
}

fn requests(change: &Change) -> Vec<Value> {
    match change {
        Change::Add { tab, title } => vec![json!({"addSheet": {"properties": {
            "sheetId": tab, "title": title, "gridProperties": {
                "rowCount": sheet::ROWS, "columnCount": GRID_COLUMNS
            }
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
            "rows": rows(values), "fields": fields(values)
        }})],
        Change::Append { tab, rows: values } => vec![json!({"appendCells": {
            "sheetId": tab, "rows": rows(values), "fields": fields(values)
        }})],
        Change::Format { tab, role } => format(*tab, role),
        Change::Map {
            tab,
            merges,
            places,
        } => map(*tab, merges, places),
        Change::Stats { tab, orders } => stats(*tab, orders),
        Change::Mark { store } => vec![json!({"createDeveloperMetadata": {"developerMetadata": {
            "metadataKey": "stortop", "metadataValue": store,
            "location": {"spreadsheet": true}, "visibility": "PROJECT"
        }}})],
    }
}

/// A colour as Sheets takes it, from `0xRRGGBB`.
fn colour(rgb: u32) -> Value {
    let part = |shift: u32| f64::from((rgb >> shift) & 0xff) / 255.0;
    json!({"rgbColor": {"red": part(16), "green": part(8), "blue": part(0)}})
}
/// Tabs the merchant fills in, tabs both write, and tabs Stor writes.
const YOURS: u32 = 0x1a7f4b;
const SHARED: u32 = 0xd99a00;
const STORS: u32 = 0x8a8f98;

/// The looks of a role's tab: who writes what is told by colour, each name explains itself
/// when pointed at, and a cell that takes one of a few words offers them. Nothing here
/// changes a value, and a protected cell only warns.
fn format(tab: i64, role: &'static Role) -> Vec<Value> {
    let settings = std::ptr::eq(role, &sheet::STORE) || std::ptr::eq(role, &sheet::PAYMENTS);
    let shade = if std::ptr::eq(role, &sheet::ORDERS) {
        STORS
    } else if std::ptr::eq(role, &sheet::ACCESS) || std::ptr::eq(role, &sheet::TOKENS) {
        SHARED
    } else {
        YOURS
    };
    // Rows Stor appends come with their own dates and checkboxes. Only a tab the merchant
    // types into has its empty rows made ready.
    let typed = shade == YOURS && !settings;
    let below = |column: usize| {
        json!({"sheetId": tab, "startRowIndex": 1,
               "startColumnIndex": column, "endColumnIndex": column + 1})
    };
    let repeat = |range: Value, format: Value, fields: &str| {
        json!({"repeatCell": {"range": range, "cell": {"userEnteredFormat": format},
               "fields": fields}})
    };
    let width = |from: usize, to: usize, pixels: u32| {
        json!({"updateDimensionProperties": {
            "range": {"sheetId": tab, "dimension": "COLUMNS", "startIndex": from, "endIndex": to},
            "properties": {"pixelSize": pixels}, "fields": "pixelSize"
        }})
    };
    let warn = |range: Value, what: &str| {
        json!({"addProtectedRange": {"protectedRange": {
            "range": range, "warningOnly": true, "description": what
        }}})
    };
    let mut out = vec![
        json!({"updateSheetProperties": {
            "properties": {"sheetId": tab, "tabColorStyle": colour(shade),
                           "gridProperties": {"frozenRowCount": 1,
                                              "frozenColumnCount": usize::from(typed)}},
            "fields": "tabColorStyle,gridProperties.frozenRowCount,gridProperties.frozenColumnCount"
        }}),
        // The names explain themselves.
        json!({"updateCells": {
            "start": {"sheetId": tab, "rowIndex": 0, "columnIndex": 0},
            "rows": [{"values": role.columns.iter().map(|c| json!({
                "note": c.note,
                "userEnteredFormat": {
                    "textFormat": {"bold": true, "foregroundColorStyle": colour(0xffffff)},
                    "backgroundColorStyle": colour(if c.by == By::Stor { STORS } else { YOURS }),
                    "verticalAlignment": "MIDDLE"
                }
            })).collect::<Vec<_>>()}],
            "fields": "note,userEnteredFormat(textFormat,backgroundColorStyle,verticalAlignment)"
        }}),
        warn(
            json!({"sheetId": tab, "startRowIndex": 0, "endRowIndex": 1}),
            "Stor finds the columns by these names",
        ),
    ];
    for (at, column) in role.columns.iter().enumerate() {
        out.push(width(at, at + 1, column.width));
        let wrap = if settings { "WRAP" } else { "CLIP" };
        let grey = column.by == By::Stor && !settings;
        let mut looks = json!({"wrapStrategy": wrap, "verticalAlignment": "TOP"});
        let mut fields = "userEnteredFormat(wrapStrategy,verticalAlignment".to_string();
        if grey {
            looks["backgroundColorStyle"] = colour(0xf1f3f4);
            looks["textFormat"] = json!({"foregroundColorStyle": colour(0x5f6368)});
            fields += ",backgroundColorStyle,textFormat.foregroundColorStyle";
        }
        // Text stays as typed: 007 is a SKU, and 1/2 is no date.
        let number = match column.input {
            Input::Text | Input::Suggest(_) if typed && column.by != By::Stor => {
                Some(json!({"type": "TEXT"}))
            }
            Input::Date => Some(json!({"type": "DATE_TIME", "pattern": "yyyy-mm-dd hh:mm"})),
            _ => None,
        };
        if let Some(number) = number {
            looks["numberFormat"] = number;
            fields += ",numberFormat";
        }
        out.push(repeat(below(at), looks, &(fields + ")")));
        if grey && typed {
            out.push(warn(below(at), "Stor writes this column"));
        }
        if !typed || column.by == By::Stor {
            continue;
        }
        let list = |words: &[&str]| {
            json!({"type": "ONE_OF_LIST", "values":
                words.iter().map(|w| json!({"userEnteredValue": w})).collect::<Vec<_>>()})
        };
        let (condition, strict) = match column.input {
            Input::Check => (json!({"type": "BOOLEAN"}), true),
            Input::List(words) => (list(words), true),
            Input::Suggest(words) => (list(words), false),
            Input::Date => (json!({"type": "DATE_IS_VALID"}), false),
            Input::Number => (
                json!({"type": "NUMBER_GREATER_THAN_EQ", "values": [{"userEnteredValue": "0"}]}),
                false,
            ),
            Input::Text | Input::Long => continue,
        };
        out.push(json!({"setDataValidation": {"range": below(at), "rule": {
            "condition": condition, "strict": strict, "showCustomUi": true,
            "inputMessage": column.note
        }}}));
    }
    if typed {
        // Long texts don't stretch their rows.
        out.push(json!({"updateDimensionProperties": {
            "range": {"sheetId": tab, "dimension": "ROWS", "startIndex": 1, "endIndex": sheet::ROWS},
            "properties": {"pixelSize": 36}, "fields": "pixelSize"
        }}));
    }
    // How it is going, at a glance.
    let mut flag = |column: usize, condition: Value, back: u32, front: u32| {
        out.push(json!({"addConditionalFormatRule": {"index": 0, "rule": {
            "ranges": [below(column)],
            "booleanRule": {"condition": condition, "format": {
                "backgroundColorStyle": colour(back),
                "textFormat": {"foregroundColorStyle": colour(front)}
            }}
        }}}));
    };
    let starts =
        |word: &str| json!({"type": "TEXT_STARTS_WITH", "values": [{"userEnteredValue": word}]});
    let status = if std::ptr::eq(role, &sheet::STORE) {
        Some(role.place("Value"))
    } else {
        role.columns.iter().position(|c| c.name == "Status")
    };
    if let Some(at) = status {
        for word in ["Fix", "Error"] {
            flag(at, starts(word), 0xfce8e6, 0xb3261e);
        }
        for word in ["On sale", "Live ·"] {
            flag(at, starts(word), 0xe6f4ea, 0x137333);
        }
        flag(
            at,
            json!({"type": "TEXT_EQ", "values": [{"userEnteredValue": "Live"}]}),
            0xe6f4ea,
            0x137333,
        );
        for word in [
            "manual review",
            "late payment",
            "stray payment",
            "unclaimed payment",
        ] {
            flag(at, starts(word), 0xfef7e0, 0x8a5a00);
        }
    }
    if let Some(at) = role.columns.iter().position(|c| c.name == "Left") {
        let cell = sheet::letter(at);
        let none = format!("=AND(ISNUMBER({cell}2),{cell}2=0)");
        flag(
            at,
            json!({"type": "CUSTOM_FORMULA", "values": [{"userEnteredValue": none}]}),
            0xfce8e6,
            0xb3261e,
        );
    }
    if std::ptr::eq(role, &sheet::STORE) {
        // The guide to the other tabs, right of the settings.
        let from = sheet::GUIDE_COLUMN;
        out.push(width(from - 1, from, 40));
        for (at, pixels) in [110, 110, 560].into_iter().enumerate() {
            out.push(width(from + at, from + at + 1, pixels));
        }
        out.push(repeat(
            json!({"sheetId": tab, "startRowIndex": 0,
                   "startColumnIndex": from, "endColumnIndex": from + 3}),
            json!({"wrapStrategy": "WRAP", "verticalAlignment": "TOP",
                   "backgroundColorStyle": colour(0xf8f9fa)}),
            "userEnteredFormat(wrapStrategy,verticalAlignment,backgroundColorStyle)",
        ));
    }
    out
}

/// The looks of an example of a map: everything centred, places tinted, merged cells one.
fn map(tab: i64, merges: &[Area], places: &[Area]) -> Vec<Value> {
    let range = |a: &Area| {
        json!({"sheetId": tab, "startRowIndex": a.row, "endRowIndex": a.row + a.height,
               "startColumnIndex": a.column, "endColumnIndex": a.column + a.width})
    };
    let mut out = vec![
        json!({"updateSheetProperties": {
            "properties": {"sheetId": tab, "tabColorStyle": colour(YOURS)},
            "fields": "tabColorStyle"
        }}),
        json!({"repeatCell": {
            "range": {"sheetId": tab},
            "cell": {"userEnteredFormat": {
                "horizontalAlignment": "CENTER", "verticalAlignment": "MIDDLE",
                "wrapStrategy": "WRAP", "numberFormat": {"type": "TEXT"},
                "textFormat": {"foregroundColorStyle": colour(0x5f6368)}}},
            "fields": "userEnteredFormat(horizontalAlignment,verticalAlignment,wrapStrategy,numberFormat,textFormat.foregroundColorStyle)"
        }}),
    ];
    out.extend(
        merges
            .iter()
            .map(|a| json!({"mergeCells": {"range": range(a), "mergeType": "MERGE_ALL"}})),
    );
    out.extend(places.iter().map(|a| {
        json!({"repeatCell": {
            "range": range(a),
            "cell": {"userEnteredFormat": {"backgroundColorStyle": colour(0xe6f4ea),
                     "textFormat": {"foregroundColorStyle": colour(0x137333)}}},
            "fields": "userEnteredFormat(backgroundColorStyle,textFormat.foregroundColorStyle)"
        }})
    }));
    out
}

/// A tab title quoted for a formula: `'It''s'`.
fn quoted(title: &str) -> String {
    format!("'{}'", title.replace('\'', "''"))
}

/// Four summaries of the Orders tab, as formulas (they follow every new sale), each with
/// its chart beside the tables: sales per day, by token, by network, and the products sold
/// most. Every column is named by its own reference, which Sheets keeps right when columns
/// are moved or added.
fn stats(tab: i64, orders: &str) -> Vec<Value> {
    // An order left for review (Status `manual review`) is no sale yet (when it is paid a
    // row of its own says so), and a stray or unclaimed payment is none at all.
    let columns: Vec<String> = [
        "Date", "Product", "Quantity", "Amount", "Token", "Network", "Status",
    ]
    .iter()
    .map(|name| {
        let at = sheet::letter(sheet::ORDERS.place(name));
        format!("{}!{at}2:{at}", quoted(orders))
    })
    .collect();
    let source = format!("HSTACK({})", columns.join(","));
    // QUERY tells a column's type by its values, and refuses to sum or date an empty one.
    let first = &columns[0];
    let query = |select: &str| {
        Cell::Formula(format!(
            "=IF(COUNTA({first})=0,\"No sales yet\",QUERY({source},\"{select}\",0))"
        ))
    };
    let sale =
        "Col7 <> 'manual review' and Col7 <> 'stray payment' and Col7 <> 'unclaimed payment'";
    let tables = [
        (
            0,
            "Sales per day",
            format!(
                "select toDate(Col1), count(Col7) where Col1 is not null and {sale} group by toDate(Col1) label toDate(Col1) 'Day', count(Col7) 'Sales'"
            ),
        ),
        (
            3,
            "Sales by token",
            format!(
                "select Col5, count(Col7), sum(Col4) where Col5 is not null and {sale} group by Col5 label Col5 'Token', count(Col7) 'Sales', sum(Col4) 'Amount'"
            ),
        ),
        (
            7,
            "Sales by network",
            format!(
                "select Col6, count(Col7) where Col6 is not null and {sale} group by Col6 label Col6 'Network', count(Col7) 'Sales'"
            ),
        ),
        (
            10,
            "Top products",
            format!(
                "select Col2, sum(Col3) where Col2 is not null and {sale} group by Col2 order by sum(Col3) desc limit 10 label Col2 'Product', sum(Col3) 'Sold'"
            ),
        ),
    ];
    let mut out = vec![json!({"updateSheetProperties": {
        "properties": {"sheetId": tab, "tabColorStyle": colour(STORS)},
        "fields": "tabColorStyle"
    }})];
    for (column, title, select) in tables {
        out.extend(requests(&Change::Write {
            tab,
            row: 0,
            column,
            rows: vec![vec![Cell::Header(title.into())], vec![query(&select)]],
        }));
    }
    let range = |column: usize| {
        json!({"sources": [{
            "sheetId": tab, "startRowIndex": 2, "endRowIndex": 1000,
            "startColumnIndex": column, "endColumnIndex": column + 1
        }]})
    };
    // The charts go right of the tables.
    let position = |index: usize| {
        json!({"overlayPosition": {
            "anchorCell": {"sheetId": tab, "rowIndex": index * 18, "columnIndex": 13},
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
        // Plain text leaves the cell's format and lists as they are.
        assert_eq!(fields(&[vec![sheet::text("x")]]), "userEnteredValue");
        assert_eq!(
            fields(&[vec![sheet::text("x"), Cell::Check(true)]]),
            "userEnteredValue,dataValidation"
        );
        assert_eq!(cell(&Cell::Empty), json!({}));
    }
    #[test]
    fn a_merged_range_is_an_area() {
        let of = |range: Value| area(&range);
        assert_eq!(
            of(json!({"endRowIndex": 2, "startColumnIndex": 1, "endColumnIndex": 5})),
            Area {
                row: 0,
                column: 1,
                height: 2,
                width: 4
            }
        );
        let merged = map(
            7,
            &[of(json!({"endRowIndex": 2, "endColumnIndex": 3}))],
            &[],
        );
        assert_eq!(merged[2]["mergeCells"]["range"]["endColumnIndex"], 3);
    }
    #[test]
    fn stats_quote_the_orders_title_and_add_four_charts() {
        let requests = stats(7, "It's");
        let charts = requests
            .iter()
            .filter(|r| r.get("addChart").is_some())
            .count();
        assert_eq!(charts, 4);
        let text = serde_json::to_string(&requests).unwrap();
        // An order left for review and a stray payment are no sale in any of the four tables.
        assert_eq!(
            text.matches("Col7 <> 'stray payment' and Col7 <> 'unclaimed payment'")
                .count(),
            4
        );
        // QUERY fails on empty columns, so a store without sales never asks it.
        assert_eq!(text.matches("=IF(COUNTA('It''s'!A2:A)=0,").count(), 4);
        // Columns by reference, in the order the queries number them.
        assert_eq!(
            text.matches(
                "HSTACK('It''s'!A2:A,'It''s'!D2:D,'It''s'!E2:E,'It''s'!F2:F,'It''s'!G2:G,'It''s'!H2:H,'It''s'!I2:I)"
            )
            .count(),
            4
        );
    }
    #[test]
    fn a_formatted_tab_explains_its_columns_and_keeps_every_value() {
        for role in [
            &sheet::STORE,
            &sheet::PRODUCTS,
            &sheet::POSTS,
            &sheet::PAYMENTS,
            &sheet::ORDERS,
            &sheet::ACCESS,
            &sheet::TOKENS,
        ] {
            let requests = format(3, role);
            let text = serde_json::to_string(&requests).unwrap();
            assert!(!text.contains("userEnteredValue,") && !text.contains("\"formulaValue\""));
            for column in role.columns {
                assert!(!column.note.is_empty(), "{} {}", role.title, column.name);
            }
            // Nobody is locked out of their own sheet.
            assert_eq!(
                text.matches("addProtectedRange").count(),
                text.matches("\"warningOnly\":true").count()
            );
        }
        let products = serde_json::to_string(&format(3, &sheet::PRODUCTS)).unwrap();
        assert!(products.contains("\"subscription\"") && products.contains("BOOLEAN"));
        // Stor appends to Orders and Access: nothing is prepared in their empty rows.
        for role in [&sheet::ORDERS, &sheet::ACCESS] {
            assert!(
                !serde_json::to_string(&format(3, role))
                    .unwrap()
                    .contains("setDataValidation")
            );
        }
    }
}
