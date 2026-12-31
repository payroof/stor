//! Seats of a block: a stand of a stadium, a coach of a train. The map draws a block as one
//! cell that says how many rows it has and how many seats each, so tens of thousands of
//! seats are a few dozen rows here. A seat is told by its SKU alone (`match~101.5.12`: the
//! block 101, row 5, seat 12), and becomes a row of `products`, like any other place, when
//! a buyer first takes it.
use super::catalog;
use crate::{App, http::error::Result, stores::StoreId};
use serde_json::{Value, json};
use sqlx::Row;

/// Most rows of a block, seats of a row, and seats of all blocks of a map.
pub const ROWS_MAX: u32 = 99;
pub const SEATS_MAX: u32 = 99;
pub const ALL_MAX: u64 = 150_000;
/// The longest code of a block: what a SKU has left for `.99.99`.
const CODE_MAX: usize = 64 - catalog::PARENT_SKU_MAX - 1 - 6;

/// Rows of seats sold alike.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub code: String,
    pub name: String,
    pub note: String,
    /// The [`catalog::Tier`] its seats are sold at.
    pub tier: String,
    pub access: Option<super::access::Access>,
    pub rows: u32,
    /// The seats of a row, by the aisles between them.
    pub groups: Vec<u32>,
}
impl Block {
    pub fn seats(&self) -> u32 {
        self.groups.iter().sum()
    }
}
/// What the SKUs of a block's seats begin with, made of its name alone.
pub fn code(name: &str) -> String {
    let sku = catalog::choice_sku("", name);
    let code = sku.trim_start_matches('~');
    if code.len() <= CODE_MAX {
        code.into()
    } else {
        hex::encode(&crate::crypto::hash_bytes(name.as_bytes())[..6])
    }
}
/// A seat, as its SKU tells it.
#[derive(Debug, PartialEq)]
pub struct Seat<'a> {
    pub product: &'a str,
    pub block: &'a str,
    pub row: u32,
    pub seat: u32,
}
pub fn parse(sku: &str) -> Option<Seat<'_>> {
    let (product, place) = sku.rsplit_once('~')?;
    let mut parts = place.rsplitn(3, '.');
    // One seat has one SKU: `05` is not `5`.
    let mut number = || {
        let text = parts.next()?;
        text.parse::<u32>()
            .ok()
            .filter(|n| *n > 0 && n.to_string() == text)
    };
    let (seat, row) = (number()?, number()?);
    let block = parts.next().filter(|b| !b.is_empty())?;
    Some(Seat {
        product,
        block,
        row,
        seat,
    })
}
/// Makes sure the seat a SKU names is there to be taken, if it is a seat of a block on sale.
/// Any other SKU is left alone.
pub async fn open(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    sku: &str,
) -> sqlx::Result<()> {
    let Some(seat) = parse(sku) else {
        return Ok(());
    };
    sqlx::query(
        "INSERT INTO products(store_id,sku,kind,parent,name,note,tier,title,description,access,
                              address,capacity,delivery_ciphertext,source_revision,block,seat_row,seat)
         SELECT p.store_id,?2,p.kind,p.sku,b.name||', row '||?5||', seat '||?6,b.note,b.tier,
                p.title||' · '||b.name||', row '||?5||', seat '||?6,'',b.access,
                p.address,1,'',p.source_revision,b.code,?5,?6
         FROM products p JOIN blocks b ON b.store_id=p.store_id AND b.sku=p.sku
         WHERE p.store_id=?1 AND p.sku=?3 AND p.active=1 AND b.code=?4 AND ?5<=b.rows AND ?6<=b.seats
         ON CONFLICT(store_id,sku) DO NOTHING",
    )
    .bind(&store.0)
    .bind(sku)
    .bind(seat.product)
    .bind(seat.block)
    .bind(seat.row)
    .bind(seat.seat)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
/// Makes `blocks` the ones of a product, and what is known of its seats follow them.
pub async fn publish(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    product: &str,
    blocks: &[Block],
) -> anyhow::Result<()> {
    for (position, block) in blocks.iter().enumerate() {
        sqlx::query(
            "INSERT INTO blocks(store_id,sku,code,position,name,note,tier,access,rows,seats,groups_json)
             VALUES(?,?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT(store_id,sku,code) DO UPDATE SET position=excluded.position,
                 name=excluded.name,note=excluded.note,tier=excluded.tier,access=excluded.access,
                 rows=excluded.rows,seats=excluded.seats,groups_json=excluded.groups_json
             WHERE (position,name,note,tier,access,rows,groups_json) IS NOT
                   (excluded.position,excluded.name,excluded.note,excluded.tier,excluded.access,
                    excluded.rows,excluded.groups_json)",
        )
        .bind(&store.0)
        .bind(product)
        .bind(&block.code)
        .bind(position as i64)
        .bind(&block.name)
        .bind(&block.note)
        .bind(&block.tier)
        .bind(block.access.map(|a| a.to_string()))
        .bind(block.rows)
        .bind(block.seats())
        .bind(serde_json::to_string(&block.groups)?)
        .execute(&mut **tx)
        .await?;
    }
    let codes: Vec<&str> = blocks.iter().map(|b| b.code.as_str()).collect();
    sqlx::query(
        "DELETE FROM blocks WHERE store_id=? AND sku=? AND code NOT IN (SELECT value FROM json_each(?))",
    )
    .bind(&store.0)
    .bind(product)
    .bind(serde_json::to_string(&codes)?)
    .execute(&mut **tx)
    .await?;
    // A seat its block no longer has stays for its orders, and is not sold again.
    sqlx::query(
        "UPDATE products AS c SET active=0
         WHERE store_id=? AND parent=? AND block<>'' AND active=1 AND NOT EXISTS(
           SELECT 1 FROM blocks b WHERE b.store_id=c.store_id AND b.sku=c.parent AND b.code=c.block
             AND c.seat_row<=b.rows AND c.seat<=b.seats)",
    )
    .bind(&store.0)
    .bind(product)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "UPDATE products AS c SET active=1,kind=p.kind,address=p.address,note=b.note,tier=b.tier,
                access=b.access,name=b.name||', row '||c.seat_row||', seat '||c.seat,
                title=p.title||' · '||b.name||', row '||c.seat_row||', seat '||c.seat
         FROM products p JOIN blocks b ON b.store_id=p.store_id AND b.sku=p.sku
         WHERE c.store_id=?1 AND c.parent=?2 AND c.block=b.code AND p.store_id=?1 AND p.sku=?2
           AND c.seat_row<=b.rows AND c.seat<=b.seats
           AND (c.active,c.kind,c.address,c.note,c.tier,c.access,c.title) IS NOT
               (1,p.kind,p.address,b.note,b.tier,b.access,
                p.title||' · '||b.name||', row '||c.seat_row||', seat '||c.seat)",
    )
    .bind(&store.0)
    .bind(product)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
/// A product's blocks as the storefront draws them, each with how many of its seats are free.
pub async fn list(app: &App, store: &StoreId, product: &str) -> Result<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT b.code,b.name,b.note,b.tier,b.access,b.rows,b.groups_json,b.rows*b.seats-
                (SELECT COUNT(*) FROM products c JOIN stock_left l ON l.store_id=c.store_id AND l.sku=c.sku
                 WHERE c.store_id=b.store_id AND c.parent=b.sku AND c.block=b.code AND c.active=1
                   AND l.available<=0) AS free
         FROM blocks b WHERE b.store_id=? AND b.sku=? ORDER BY b.position",
    )
    .bind(&store.0)
    .bind(product)
    .fetch_all(&app.db)
    .await?;
    rows.iter()
        .map(|r| {
            let code: &str = r.get("code");
            Ok(json!({
                "code": code, "name": r.get::<&str,_>("name"), "note": r.get::<&str,_>("note"),
                "tier": r.get::<&str,_>("tier"), "access": r.get::<Option<&str>,_>("access"),
                "rows": r.get::<i64,_>("rows"), "free": r.get::<i64,_>("free"),
                "groups": serde_json::from_str::<Value>(r.get("groups_json"))?,
                // A seat's SKU is this, its row, a dot and its number.
                "seats": format!("{product}~{code}."),
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_seat_is_told_by_its_sku() {
        let sku = format!("cup-final~{}.5.12", code("101"));
        assert_eq!(
            parse(&sku),
            Some(Seat {
                product: "cup-final",
                block: "101",
                row: 5,
                seat: 12
            })
        );
        assert_eq!(parse("train~Coach-2.1.4").unwrap().block, "Coach-2");
        assert_eq!(parse("train~A.1.1.4").unwrap().block, "A.1");
        for other in [
            "show~A5", "show", "a~1.2", "a~.1.2", "a~b.01.2", "a~b.0.2", "a~b.1.+2",
        ] {
            assert_eq!(parse(other), None, "{other}");
        }
        // However long its name is, there is room for its seats.
        let long = code("The north-western balcony");
        assert!(catalog::valid_sku(&format!(
            "{}~{long}.99.99",
            "x".repeat(40)
        )));
        assert_eq!(long, code("The north-western balcony"));
    }
}
