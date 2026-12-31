//! The queries that run all the time (every second, every request, every sync) must be
//! served by an index, so that a million orders, events or codes cost what a hundred do.
//! Each is asked `EXPLAIN QUERY PLAN` against the migrated schema, and must name the index
//! meant for it and never scan a table that grows. The SQL is the code's, with its
//! parameters replaced by values; when a query there changes, change it here.
use sqlx::Row;

/// The plan of `sql`, one line a step.
async fn plan(db: &sqlx::SqlitePool, sql: &str) -> Vec<String> {
    sqlx::query(sqlx::AssertSqlSafe(format!("EXPLAIN QUERY PLAN {sql}")))
        .fetch_all(db)
        .await
        .unwrap_or_else(|e| panic!("{e}: {sql}"))
        .iter()
        .map(|r| r.get::<String, _>("detail"))
        .collect()
}

/// Tables that grow with sales, visitors or time. A step that scans one whole is a bug.
const GROWING: [&str; 19] = [
    "orders",
    "order_addresses",
    "order_quotes",
    "customers",
    "carts",
    "payments",
    "stray_payments",
    "unclaimed_payments",
    "allocations",
    "received_events",
    "sales_outbox",
    "event_outbox",
    "access_outbox",
    "code_outbox",
    "codes",
    "access_grants",
    "rate_limits",
    "posts",
    "post_access",
];

async fn uses(db: &sqlx::SqlitePool, name: &str, sql: &str, index: &str) {
    let steps = plan(db, sql).await;
    let all = steps.join("\n");
    assert!(
        all.contains(index),
        "{name} should use {index}, but its plan is:\n{all}"
    );
    for step in &steps {
        for table in GROWING {
            assert!(
                step.trim() != format!("SCAN {table}")
                    && !step.starts_with(&format!("SCAN {table} ")),
                "{name} scans {table}:\n{all}"
            );
        }
    }
}

#[tokio::test]
async fn the_hot_queries_are_served_by_their_indexes() {
    let db = stortop::db::connect("sqlite::memory:").await.unwrap();
    let cases: Vec<(&str, String, &str)> = vec![
        // Every second.
        (
            "the orders whose deadline or hold end passed",
            "SELECT store_id,id FROM orders WHERE due_at<=1 ORDER BY due_at LIMIT 100".into(),
            "order_deadline",
        ),
        (
            "orders whose address is still being made",
            "SELECT store_id,id,connection_id FROM orders WHERE status='creating' AND created_at<1 LIMIT 10".into(),
            "order_mapping",
        ),
        // Every few seconds.
        (
            "the stores whose events are due",
            "SELECT s.id FROM stores s
             WHERE s.status='active' AND s.events_url IS NOT NULL AND s.events_after<=1
               AND EXISTS(SELECT 1 FROM event_outbox e WHERE e.store_id=s.id AND e.failed_at IS NULL)
             ORDER BY s.events_after,s.id LIMIT 32".into(),
            "event_queue",
        ),
        (
            "a store's oldest events",
            "SELECT seq,id,order_id,type,created_at,attempts FROM event_outbox
             WHERE store_id='s' AND failed_at IS NULL ORDER BY seq LIMIT 10".into(),
            "event_queue",
        ),
        (
            "the stores to sync",
            "SELECT id FROM stores WHERE status='active' AND next_sync<=1 ORDER BY next_sync LIMIT 32".into(),
            "store_sync",
        ),
        (
            "the stores with Orders rows waiting",
            "SELECT s.id FROM stores s WHERE s.status='active' AND s.orders_tab IS NOT NULL
               AND EXISTS(SELECT 1 FROM sales_outbox h WHERE h.store_id=s.id AND h.next_attempt<=1) LIMIT 20".into(),
            "sales_due",
        ),
        (
            "the stores with Access rows waiting",
            "SELECT s.id FROM stores s WHERE s.status='active' AND s.access_tab IS NOT NULL
               AND EXISTS(SELECT 1 FROM access_outbox a
                          WHERE a.store_id=s.id AND a.appended_at IS NULL AND a.next_attempt<=1) LIMIT 20".into(),
            "access_outbox_due",
        ),
        (
            "the stores with codes waiting to be written",
            "SELECT s.id FROM stores s WHERE s.status='active' AND s.codes_tab IS NOT NULL
               AND EXISTS(SELECT 1 FROM code_outbox o
                          WHERE o.store_id=s.id AND o.written_at IS NULL AND o.next_attempt<=1) LIMIT 20".into(),
            "code_outbox_due",
        ),
        // Every request.
        (
            "a customer's checkout in progress",
            "SELECT EXISTS(SELECT 1 FROM orders WHERE store_id='s' AND customer_hash=x'00' AND status='creating')".into(),
            "order_customer",
        ),
        (
            "the orders of a key",
            "SELECT id FROM orders WHERE store_id='s' AND access_hash=x'00' AND status='delivered'".into(),
            "order_access",
        ),
        (
            "the delivered orders of a customer",
            "SELECT id FROM orders WHERE store_id='s' AND customer_hash=x'00' AND status='delivered'".into(),
            "order_customer",
        ),
        (
            "the order a webhook is about",
            "SELECT id FROM orders
             WHERE store_id='s' AND reference='r' AND shared=0 AND connection_id IN
                   (SELECT id FROM connections WHERE store_id='s' AND origin='o' AND project_id='p')".into(),
            "order_reference",
        ),
        (
            "the order a payment to a shared address is for",
            "SELECT o.id FROM order_quotes q CROSS JOIN orders o ON o.store_id=q.store_id AND o.id=q.order_id
             WHERE q.store_id='s' AND q.reference='r' AND q.asset='a' AND q.amount='1'
               AND o.shared=1 AND o.status<>'failed' AND o.created_at<=1
               AND NOT EXISTS(SELECT 1 FROM payments p WHERE p.store_id=o.store_id AND p.order_id=o.id)
             ORDER BY o.created_at DESC LIMIT 1".into(),
            "quote_amount",
        ),
        (
            "an amount free at a shared address",
            "SELECT value FROM json_each('[1]') WHERE NOT EXISTS(
               SELECT 1 FROM order_quotes WHERE store_id='s' AND reference='r' AND asset='a' AND amount=value)
             LIMIT 1".into(),
            "quote_amount",
        ),
        (
            "the order a transfer was counted for",
            "SELECT p.order_id FROM payments p INDEXED BY payment_transfer JOIN orders o ON o.store_id=p.store_id AND o.id=p.order_id
             WHERE p.store_id='s' AND p.transfer='t' AND o.reference='r'".into(),
            "payment_transfer",
        ),
        (
            "the stores with unclaimed payments to tell of",
            "SELECT s.id FROM stores s WHERE s.status='active' AND s.orders_tab IS NOT NULL
               AND EXISTS(SELECT 1 FROM unclaimed_payments u WHERE u.store_id=s.id AND u.confirmed=1
                          AND u.written_at IS NULL AND u.next_attempt<=1) LIMIT 20".into(),
            "unclaimed_due",
        ),
        (
            "the places of a map",
            "SELECT c.sku FROM products o JOIN products c ON c.store_id=o.store_id AND c.parent=o.sku AND c.active=1 AND c.block=''
             WHERE o.store_id='s' AND o.sku='k' ORDER BY c.parent,c.position".into(),
            "product_choices",
        ),
        (
            "an order's address on a chain",
            "SELECT address FROM order_addresses WHERE store_id='s' AND order_id='o' AND chain='c'".into(),
            "sqlite_autoindex_order_addresses",
        ),
        (
            "what an order received",
            "SELECT amount,confirmed,block_time FROM payments WHERE store_id='s' AND order_id='o'".into(),
            "sqlite_autoindex_payments",
        ),
        (
            "whether a stray transfer of an order confirmed",
            "SELECT EXISTS(SELECT 1 FROM stray_payments WHERE store_id='s' AND order_id='o' AND confirmed=1)".into(),
            "sqlite_autoindex_stray_payments",
        ),
        (
            "a webhook already received",
            "SELECT body_hash FROM received_events WHERE store_id='s' AND connection_id='c' AND id='e'".into(),
            "sqlite_autoindex_received_events",
        ),
        (
            "what a key holds",
            "SELECT sku,starts_at,ends_at FROM access_effective WHERE store_id='s' AND key_hash=x'00'".into(),
            "access_grant_key",
        ),
        (
            "the free codes of a product, in order",
            "SELECT c.hash,c.ciphertext FROM codes c WHERE c.store_id='s' AND c.sku='k' AND c.order_id='' ORDER BY c.row LIMIT 5".into(),
            "code_sku",
        ),
        (
            "a page of the feed",
            "SELECT p.id FROM posts p WHERE p.store_id='s' AND p.published_at<=1
               AND NOT EXISTS(SELECT 1 FROM post_access a WHERE a.store_id=p.store_id AND a.post_id=p.id)
             ORDER BY p.published_at DESC,p.id DESC LIMIT 21".into(),
            "posts_newest",
        ),
        (
            "the browsers a key is open in",
            "SELECT id_hash FROM customers WHERE store_id='s' AND access_hash=x'00' ORDER BY access_at DESC".into(),
            "customer_access",
        ),
        (
            "the amounts an order asked for",
            "SELECT asset,amount FROM order_quotes WHERE store_id='s' AND order_id='o'".into(),
            "sqlite_autoindex_order_quotes",
        ),
        // What is forgotten.
        (
            "seats nobody has",
            "SELECT p.rowid FROM products p WHERE p.block<>'' AND p.sold=0 AND p.reserved=0
               AND NOT EXISTS(SELECT 1 FROM carts k WHERE k.store_id=p.store_id AND k.sku=p.sku)
               AND NOT EXISTS(SELECT 1 FROM allocations a WHERE a.store_id=p.store_id AND a.sku=p.sku)
               AND NOT EXISTS(SELECT 1 FROM access_grants g WHERE g.store_id=p.store_id AND g.sku=p.sku) LIMIT 500".into(),
            "product_seats",
        ),
        (
            "expired proofs",
            "DELETE FROM altcha_replay WHERE rowid IN (SELECT rowid FROM altcha_replay WHERE expires_at<1 LIMIT 500)".into(),
            "altcha_expiry",
        ),
        (
            "expired rate-limit counters",
            "DELETE FROM rate_limits WHERE rowid IN (SELECT rowid FROM rate_limits WHERE expires_at<1 LIMIT 500)".into(),
            "rate_limit_expiry",
        ),
        (
            "old received webhooks",
            "DELETE FROM received_events WHERE rowid IN (SELECT rowid FROM received_events WHERE received_at<1 LIMIT 500)".into(),
            "received_age",
        ),
        (
            "old failed events",
            "DELETE FROM event_outbox WHERE seq IN (SELECT seq FROM event_outbox WHERE failed_at<=1 LIMIT 500)".into(),
            "event_failed",
        ),
        (
            "orders that expired unpaid",
            "SELECT store_id,id FROM orders o WHERE status IN ('expired','failed') AND expires_at<1
               AND NOT EXISTS(SELECT 1 FROM payments p WHERE p.store_id=o.store_id AND p.order_id=o.id)
               AND NOT EXISTS(SELECT 1 FROM stray_payments p WHERE p.store_id=o.store_id AND p.order_id=o.id)
               AND NOT EXISTS(SELECT 1 FROM sales_outbox h WHERE h.store_id=o.store_id AND h.order_id=o.id)
               AND NOT EXISTS(SELECT 1 FROM event_outbox e WHERE e.store_id=o.store_id AND e.order_id=o.id)
             LIMIT 500".into(),
            "order_dead",
        ),
        (
            "customers nobody has seen for a while",
            "SELECT store_id,id_hash FROM customers c WHERE seen_at<1
               AND NOT EXISTS(SELECT 1 FROM orders o WHERE o.store_id=c.store_id AND o.customer_hash=c.id_hash)
             LIMIT 500".into(),
            "customer_seen",
        ),
    ];
    for (name, sql, index) in &cases {
        uses(&db, name, sql, index).await;
    }
}
