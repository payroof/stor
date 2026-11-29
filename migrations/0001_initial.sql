-- A store is one permanent mapping: subdomain = source (a Google Sheet). Everything the
-- merchant edits lives in the source; this database keeps only what checkout needs.
CREATE TABLE stores (
  id TEXT PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  source_kind TEXT NOT NULL,
  source_id TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','inactive')),
  metadata_json TEXT NOT NULL,
  revision INTEGER NOT NULL DEFAULT 0 CHECK(revision>=0),
  -- Where Stor writes in the source: the Payments status cell and the History tab.
  status_tab INTEGER,
  status_row INTEGER,
  history_tab INTEGER,
  -- The Access tab, when Stor last read it whole and what it granted then (a digest).
  -- Access paid orders grant stays in effect from Stor's own records until a read that
  -- began after it was appended to the tab: from then on the tab decides.
  access_tab INTEGER,
  access_read_at INTEGER NOT NULL DEFAULT 0,
  access_digest BLOB,
  -- The last status written to the source, so an unchanged one is not written again.
  status_text TEXT,
  -- Since when the source can't be read; the store is deactivated after a while.
  failing_since INTEGER,
  next_sync INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX one_store_per_source ON stores(source_kind, source_id) WHERE status='active';
CREATE INDEX store_sync ON stores(next_sync) WHERE status='active';
CREATE TRIGGER immutable_store BEFORE UPDATE OF id,slug,source_kind,source_id ON stores
BEGIN SELECT RAISE(ABORT,'immutable_store'); END;

CREATE TABLE products (
  store_id TEXT NOT NULL REFERENCES stores(id),
  sku TEXT NOT NULL,
  title TEXT NOT NULL,
  description TEXT NOT NULL,
  -- The first price as the merchant wrote it, for display: `$25`, `25 USDC`.
  price TEXT NOT NULL DEFAULT '',
  -- What buying it grants the order's access key: NULL (nothing), `lifetime`, or a
  -- period such as `1 month`. With a period, `capacity` is how many keys may hold it
  -- at once, and the keys holding it count against it instead of `sold`.
  access TEXT,
  payments_json TEXT NOT NULL,
  images_json TEXT NOT NULL DEFAULT '[]',
  capacity INTEGER NOT NULL CHECK(capacity>=0),
  reserved INTEGER NOT NULL DEFAULT 0 CHECK(reserved>=0),
  sold INTEGER NOT NULL DEFAULT 0 CHECK(sold>=0),
  active INTEGER NOT NULL DEFAULT 1 CHECK(active IN (0,1)),
  delivery_ciphertext TEXT NOT NULL,
  source_revision INTEGER NOT NULL,
  PRIMARY KEY(store_id,sku),
  CHECK(capacity>=reserved+sold)
);

CREATE TABLE customers (
  store_id TEXT NOT NULL REFERENCES stores(id),
  id_hash BLOB NOT NULL,
  created_at INTEGER NOT NULL,
  -- The access key the customer's bag buys for (from a seller's link, or the last one
  -- Stor issued them): its hash, and the key sealed to this customer.
  access_hash BLOB,
  access_ciphertext TEXT,
  PRIMARY KEY(store_id,id_hash),
  CHECK((access_hash IS NULL)=(access_ciphertext IS NULL))
);

CREATE TABLE carts (
  store_id TEXT NOT NULL,
  customer_hash BLOB NOT NULL,
  sku TEXT NOT NULL,
  quantity INTEGER NOT NULL CHECK(quantity BETWEEN 1 AND 100),
  PRIMARY KEY(store_id,customer_hash,sku),
  FOREIGN KEY(store_id,customer_hash) REFERENCES customers(store_id,id_hash),
  FOREIGN KEY(store_id,sku) REFERENCES products(store_id,sku)
);

-- The payment server and key from the source's Payments tab. A changed URL or KEY is a
-- new connection; a retired one keeps its webhook secret for its orders' late events.
CREATE TABLE connections (
  store_id TEXT NOT NULL REFERENCES stores(id),
  id TEXT NOT NULL,
  origin TEXT NOT NULL,
  project TEXT NOT NULL,
  key_hash BLOB NOT NULL,
  access_ciphertext TEXT NOT NULL,
  webhook_id TEXT NOT NULL,
  webhook_ciphertext TEXT NOT NULL,
  hook_id TEXT NOT NULL UNIQUE,
  status TEXT NOT NULL CHECK(status IN ('active','retired')),
  view_json TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY(store_id,id)
);
CREATE UNIQUE INDEX one_active_connection ON connections(store_id) WHERE status='active';

CREATE TABLE orders (
  store_id TEXT NOT NULL,
  id TEXT NOT NULL,
  customer_hash BLOB NOT NULL,
  connection_id TEXT NOT NULL,
  reference TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('creating','awaiting_payment','partial','seen','delivered','expired','late_payment','manual_review','failed')),
  chain TEXT NOT NULL,
  asset TEXT NOT NULL,
  expected_amount TEXT NOT NULL,
  address TEXT,
  items_json TEXT NOT NULL,
  delivery_ciphertext TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  transaction_id TEXT,
  -- The key the order grants access to, when one of its lines grants access.
  access_hash BLOB,
  access_ciphertext TEXT,
  PRIMARY KEY(store_id,id),
  CHECK((access_hash IS NULL)=(access_ciphertext IS NULL)),
  UNIQUE(store_id,connection_id,reference),
  FOREIGN KEY(store_id,customer_hash) REFERENCES customers(store_id,id_hash),
  FOREIGN KEY(store_id,connection_id) REFERENCES connections(store_id,id)
);
CREATE TRIGGER immutable_order BEFORE UPDATE OF store_id,id,customer_hash,connection_id,reference,chain,asset,expected_amount,items_json,delivery_ciphertext,access_hash,access_ciphertext ON orders
BEGIN SELECT RAISE(ABORT,'immutable_order'); END;
CREATE TRIGGER immutable_address BEFORE UPDATE OF address ON orders
WHEN OLD.address IS NOT NULL AND NEW.address IS NOT OLD.address
BEGIN SELECT RAISE(ABORT,'immutable_address'); END;

CREATE TABLE payments (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  transfer TEXT NOT NULL,
  amount TEXT NOT NULL,
  confirmed INTEGER NOT NULL CHECK(confirmed IN (0,1)),
  PRIMARY KEY(store_id,order_id,transfer),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);

CREATE TABLE allocations (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  sku TEXT NOT NULL,
  quantity INTEGER NOT NULL CHECK(quantity>0),
  state TEXT NOT NULL CHECK(state IN ('reserved','sold','released')),
  -- A unit of a product with a period: once sold, the key's access holds it, not `sold`.
  seat INTEGER NOT NULL DEFAULT 0 CHECK(seat IN (0,1)),
  PRIMARY KEY(store_id,order_id,sku),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id),
  FOREIGN KEY(store_id,sku) REFERENCES products(store_id,sku)
);

CREATE TABLE received_events (
  store_id TEXT NOT NULL,
  connection_id TEXT NOT NULL,
  id TEXT NOT NULL,
  body_hash BLOB NOT NULL,
  received_at INTEGER NOT NULL,
  PRIMARY KEY(store_id,connection_id,id),
  FOREIGN KEY(store_id,connection_id) REFERENCES connections(store_id,id)
);

-- Paid orders waiting to be appended to the source's History tab.
CREATE TABLE history_outbox (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  next_attempt INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(store_id,order_id),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);
CREATE TRIGGER history_order_paid AFTER UPDATE OF status ON orders
WHEN NEW.status IN ('delivered','late_payment') AND OLD.status NOT IN ('delivered','late_payment')
BEGIN
  INSERT INTO history_outbox(store_id,order_id) VALUES(NEW.store_id,NEW.id) ON CONFLICT DO NOTHING;
END;

-- What the source's Access tab grants, as last read: one row per granting row (revoked
-- rows grant nothing). Replaced whole when the tab changes. Keys are found by hash and
-- kept sealed, so a deleted tab can be written again.
CREATE TABLE access_grants (
  store_id TEXT NOT NULL REFERENCES stores(id),
  row INTEGER NOT NULL,
  key_hash BLOB NOT NULL,
  key_ciphertext TEXT NOT NULL,
  sku TEXT NOT NULL,
  starts_at INTEGER NOT NULL,
  ends_at INTEGER,
  order_id TEXT NOT NULL DEFAULT '',
  PRIMARY KEY(store_id,row),
  CHECK(ends_at IS NULL OR ends_at>starts_at)
);
CREATE INDEX access_grant_key ON access_grants(store_id,key_hash,sku);
CREATE INDEX access_grant_sku ON access_grants(store_id,sku);

-- Access granted by paid orders: appended to the Access tab, then kept in effect until
-- a read that began after the append (see stores.access_read_at) has taken it in.
CREATE TABLE access_outbox (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  sku TEXT NOT NULL,
  key_hash BLOB NOT NULL,
  starts_at INTEGER NOT NULL,
  ends_at INTEGER,
  next_attempt INTEGER NOT NULL DEFAULT 0,
  appended_at INTEGER,
  PRIMARY KEY(store_id,order_id,sku),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id),
  CHECK(ends_at IS NULL OR ends_at>starts_at)
);
CREATE INDEX access_outbox_key ON access_outbox(store_id,key_hash,sku);

-- Every grant in effect: the tab as last read, and what paid orders granted since.
CREATE VIEW access_effective AS
SELECT store_id,key_hash,sku,starts_at,ends_at FROM access_grants
UNION ALL
SELECT o.store_id,o.key_hash,o.sku,o.starts_at,o.ends_at FROM access_outbox o
JOIN stores s ON s.id=o.store_id
WHERE o.appended_at IS NULL OR o.appended_at>=s.access_read_at;

-- What can be bought of each product now. A product with a period counts the keys
-- holding it (until their access ends) instead of the units sold.
CREATE VIEW stock AS
SELECT p.store_id,p.sku,MAX(0,p.capacity-p.reserved-CASE
  WHEN p.access IS NULL OR p.access='lifetime' THEN p.sold
  ELSE (SELECT COUNT(DISTINCT e.key_hash) FROM access_effective e
        WHERE e.store_id=p.store_id AND e.sku=p.sku AND (e.ends_at IS NULL OR e.ends_at>unixepoch()))
END) AS available
FROM products p;

CREATE TABLE altcha_replay (fingerprint BLOB PRIMARY KEY, purpose TEXT NOT NULL, expires_at INTEGER NOT NULL);
CREATE TABLE rate_limits (identity BLOB NOT NULL, bucket TEXT NOT NULL, window INTEGER NOT NULL, count INTEGER NOT NULL, expires_at INTEGER NOT NULL, PRIMARY KEY(identity,bucket,window));
CREATE INDEX rate_limit_expiry ON rate_limits(expires_at);
