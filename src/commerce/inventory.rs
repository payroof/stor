//! Stock: holding it for an order in checkout, selling it when the payment confirms,
//! putting it back when the order ends unpaid, and holding it again for a payment made in
//! time that is heard of late.
use crate::{App, stores::StoreId};
use sqlx::Row;
pub async fn transition(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
    sold: bool,
) -> anyhow::Result<()> {
    let rows = sqlx::query(
        "SELECT a.sku,a.quantity,a.codes,a.seat FROM allocations a
         JOIN products p ON p.store_id=a.store_id AND p.sku=a.sku
         WHERE a.store_id=? AND a.order_id=? AND a.state='reserved'",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_all(&mut **tx)
    .await?;
    for r in rows {
        // A sold seat is held by the key's access from now on, not counted as sold.
        let counted = sold && !r.get::<bool, _>("seat");
        sqlx::query(
            "UPDATE products SET reserved=reserved-?,sold=sold+? WHERE store_id=? AND sku=?",
        )
        .bind(r.get::<i64, _>("quantity"))
        .bind(if counted {
            r.get::<i64, _>("quantity")
        } else {
            0
        })
        .bind(&store.0)
        .bind(r.get::<String, _>("sku"))
        .execute(&mut **tx)
        .await?;
        if r.get::<i64, _>("codes") > 0 {
            pool(
                tx,
                store,
                &r.get::<String, _>("sku"),
                -r.get::<i64, _>("codes"),
            )
            .await?;
        }
        sqlx::query(
            "UPDATE allocations SET state=?
             WHERE store_id=? AND order_id=? AND sku=? AND state='reserved'",
        )
        .bind(if sold { "sold" } else { "released" })
        .bind(&store.0)
        .bind(order)
        .bind(r.get::<String, _>("sku"))
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
/// Holds `codes` more (or fewer) of the pool that `sku` draws from: its product's.
async fn pool(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    sku: &str,
    codes: i64,
) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE products SET codes_reserved=codes_reserved+?3 WHERE store_id=?1
           AND sku=(SELECT COALESCE(parent,sku) FROM products WHERE store_id=?1 AND sku=?2)",
    )
    .bind(&store.0)
    .bind(sku)
    .bind(codes)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
/// Sells the order's stock: the units still reserved for it or, once its window ended
/// and they were released, the same units again if they are all still in stock. Its
/// products' codes are assigned with it: if a pool has too few free ones, nothing is
/// taken. Returns whether the order now holds its stock (and codes).
pub async fn take(
    app: &App,
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
) -> anyhow::Result<bool> {
    let held: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM allocations WHERE store_id=? AND order_id=? AND state='reserved')",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&mut **tx)
    .await?;
    if held {
        if !super::codes::assign(app, tx, store, order, "reserved").await? {
            return Ok(false);
        }
        transition(tx, store, order, true).await?;
        return Ok(true);
    }
    if short(tx, store, order).await?
        || !super::codes::assign(app, tx, store, order, "released").await?
    {
        return Ok(false);
    }
    let rows = sqlx::query(
        "SELECT a.sku,a.quantity,a.seat FROM allocations a
         JOIN products p ON p.store_id=a.store_id AND p.sku=a.sku
         WHERE a.store_id=? AND a.order_id=? AND a.state='released'",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_all(&mut **tx)
    .await?;
    for r in &rows {
        let counted = if r.get::<bool, _>("seat") {
            0
        } else {
            r.get::<i64, _>("quantity")
        };
        sqlx::query("UPDATE products SET sold=sold+? WHERE store_id=? AND sku=?")
            .bind(counted)
            .bind(&store.0)
            .bind(r.get::<String, _>("sku"))
            .execute(&mut **tx)
            .await?;
        sqlx::query(
            "UPDATE allocations SET state='sold' WHERE store_id=? AND order_id=? AND sku=?",
        )
        .bind(&store.0)
        .bind(order)
        .bind(r.get::<String, _>("sku"))
        .execute(&mut **tx)
        .await?;
    }
    Ok(true)
}
/// Whether what the order released can no longer all be had.
async fn short(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
) -> sqlx::Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM allocations a
         LEFT JOIN products p ON p.store_id=a.store_id AND p.sku=a.sku
         LEFT JOIN stock s ON s.store_id=a.store_id AND s.sku=a.sku
         WHERE a.store_id=? AND a.order_id=? AND a.state='released'
           AND (p.sku IS NULL OR p.active=0 OR s.available<a.quantity
             -- The lines of one product share its codes.
             OR s.pooled<(SELECT SUM(b.codes) FROM allocations b
                          JOIN products q ON q.store_id=b.store_id AND q.sku=b.sku
                          WHERE b.store_id=a.store_id AND b.order_id=a.order_id AND b.state='released'
                            AND COALESCE(q.parent,q.sku)=COALESCE(p.parent,p.sku))))",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&mut **tx)
    .await
}
/// Reserves again the units and codes the order released, all of them or none. Returns
/// whether the order holds its stock.
pub async fn hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    store: &StoreId,
    order: &str,
) -> anyhow::Result<bool> {
    if short(tx, store, order).await? {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE products SET reserved=reserved+a.quantity
         FROM allocations a
         WHERE a.store_id=?1 AND a.order_id=?2 AND a.state='released'
           AND products.store_id=a.store_id AND products.sku=a.sku",
    )
    .bind(&store.0)
    .bind(order)
    .execute(&mut **tx)
    .await?;
    let codes: Vec<(String, i64)> = sqlx::query_as(
        "SELECT sku,codes FROM allocations
         WHERE store_id=? AND order_id=? AND state='released' AND codes>0",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_all(&mut **tx)
    .await?;
    for (sku, codes) in codes {
        pool(tx, store, &sku, codes).await?;
    }
    sqlx::query(
        "UPDATE allocations SET state='reserved'
         WHERE store_id=? AND order_id=? AND state='released'",
    )
    .bind(&store.0)
    .bind(order)
    .execute(&mut **tx)
    .await?;
    Ok(true)
}
