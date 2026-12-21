//! Stock: holding it for an order in checkout, selling it when the payment confirms and
//! putting it back when the window ends.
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
            "UPDATE products SET reserved=reserved-?,sold=sold+?,codes_reserved=codes_reserved-?
             WHERE store_id=? AND sku=?",
        )
        .bind(r.get::<i64, _>("quantity"))
        .bind(if counted {
            r.get::<i64, _>("quantity")
        } else {
            0
        })
        .bind(r.get::<i64, _>("codes"))
        .bind(&store.0)
        .bind(r.get::<String, _>("sku"))
        .execute(&mut **tx)
        .await?;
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
    let short: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM allocations a
         LEFT JOIN products p ON p.store_id=a.store_id AND p.sku=a.sku
         LEFT JOIN stock s ON s.store_id=a.store_id AND s.sku=a.sku
         WHERE a.store_id=? AND a.order_id=? AND a.state='released'
           AND (p.sku IS NULL OR p.active=0 OR s.available<a.quantity OR s.pooled<a.codes))",
    )
    .bind(&store.0)
    .bind(order)
    .fetch_one(&mut **tx)
    .await?;
    if short || !super::codes::assign(app, tx, store, order, "released").await? {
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
/// Most orders closed in one pass.
const EXPIRE_BATCH: i64 = 100;

/// Ends the payment window of the orders whose time is up: their stock goes back on sale,
/// and the order is `expired`, or left to the merchant (`manual_review`) when something was
/// paid into it, even in another token or on another network. A correct payment that
/// arrives later still pays it. Looks without taking the writer first, so a quiet second costs a read.
pub async fn expire(app: &App) -> anyhow::Result<()> {
    let due: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM orders
         WHERE status IN ('creating','awaiting_payment','partial','seen') AND expires_at<=?)",
    )
    .bind(crate::time::now())
    .fetch_one(&app.db)
    .await?;
    if !due {
        return Ok(());
    }
    let mut tx = crate::db::write(&app.db).await?;
    let orders = sqlx::query(
        "SELECT store_id,id FROM orders
         WHERE status IN ('creating','awaiting_payment','partial','seen') AND expires_at<=?
         ORDER BY expires_at LIMIT ?",
    )
    .bind(crate::time::now())
    .bind(EXPIRE_BATCH)
    .fetch_all(&mut *tx)
    .await?;
    for r in orders {
        let store = StoreId(r.get("store_id"));
        let id: String = r.get("id");
        transition(&mut tx, &store, &id, false).await?;
        sqlx::query(
            "UPDATE orders SET status=CASE WHEN EXISTS(
                 SELECT 1 FROM payments WHERE store_id=orders.store_id AND order_id=orders.id)
             OR EXISTS(
                 SELECT 1 FROM stray_payments
                 WHERE store_id=orders.store_id AND order_id=orders.id AND confirmed=1)
             THEN 'manual_review' ELSE 'expired' END WHERE store_id=? AND id=?",
        )
        .bind(&store.0)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
        // An expired order is still asked about for a while: the buyer may pay late.
        crate::payroof::reconcile::schedule(&mut *tx, &store, &id, app.config.reconcile_days)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
