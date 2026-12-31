-- Stor's database. A store is one permanent mapping: subdomain = source (a Google Sheet).
-- Everything the merchant edits lives in the source; this database keeps only what
-- checkout needs, so it stays small however long Stor runs.
--
-- Every query a worker or a request runs often is served by an index named here, and every
-- table that grows with sales or visitors has a retention rule (see `src/retention.rs`).
-- `tests/indexes.rs` asserts the plans of the hot ones.
CREATE TABLE stores (
  id TEXT PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  source_kind TEXT NOT NULL,
  source_id TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','inactive')),
  metadata_json TEXT NOT NULL,
  -- Its pages, in order (see `Section`): the Sections tab as last read, or without one a
  -- section for each type of product and one for the posts.
  sections_json TEXT NOT NULL DEFAULT '[]',
  revision INTEGER NOT NULL DEFAULT 0 CHECK(revision>=0),
  -- Where Stor writes in the source: the Store tab's status cell and the Orders tab.
  status_tab INTEGER,
  status_row INTEGER,
  status_column INTEGER,
  orders_tab INTEGER,
  -- The Access tab, when Stor last read it whole and what it granted then (a digest).
  -- Access paid orders grant stays in effect from Stor's own records until a read that
  -- began after it was appended to the tab: from then on the tab decides.
  access_tab INTEGER,
  access_read_at INTEGER NOT NULL DEFAULT 0,
  access_digest BLOB,
  -- The Codes tab, when Stor last read it whole. NULL: there is none (never made, or
  -- deleted), and products that have codes can't be sold. Codes Stor assigned stay
  -- taken until a read that began after they were written to the tab.
  codes_tab INTEGER,
  codes_read_at INTEGER NOT NULL DEFAULT 0,
  -- Where the store's own systems are told of paid orders (the Payments tab's EVENTS), and
  -- the secret that signs what is sent (EVENTS SECRET), sealed. Both or neither: with
  -- neither, no event is queued.
  events_url TEXT,
  events_secret_ciphertext TEXT,
  -- Not before when the store's events are tried again: a failing endpoint is left alone
  -- for a while whatever its queue holds, and one store never delays another's.
  events_after INTEGER NOT NULL DEFAULT 0,
  -- The last status written to the source, so an unchanged one is not written again.
  status_text TEXT,
  -- Since when the source can't be read; the store is deactivated after a while.
  failing_since INTEGER,
  next_sync INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  CHECK((events_url IS NULL)=(events_secret_ciphertext IS NULL))
);
CREATE UNIQUE INDEX one_store_per_source ON stores(source_kind, source_id) WHERE status='active';
CREATE INDEX store_sync ON stores(next_sync) WHERE status='active';
CREATE INDEX store_events ON stores(events_after) WHERE status='active' AND events_url IS NOT NULL;
CREATE TRIGGER immutable_store BEFORE UPDATE OF id,slug,source_kind,source_id ON stores
BEGIN SELECT RAISE(ABORT,'immutable_store'); END;

CREATE TABLE products (
  store_id TEXT NOT NULL REFERENCES stores(id),
  sku TEXT NOT NULL,
  -- What it is (see `Kind`): how the storefront shows it. `post` is one post of the Posts
  -- tab, sold by itself: its SKU is the post's ID.
  kind TEXT NOT NULL CHECK(kind IN ('goods','software','download','subscription','service','booking','ticket','slot','donation','campaign','post')),
  -- A product sold in several ways (`choice`) has a row of its own for each: an option
  -- (`options`), a place on a map (`map`), a time (`hours`) or a night (`nights`). Such a row names its product in `parent`, is
  -- called `name` there, and is what the bag, stock, access and orders hold. The product
  -- itself is then only shown. What a product says of itself (its description, images,
  -- questions, sale window, delivery) is kept on the product's own row alone.
  parent TEXT,
  name TEXT NOT NULL DEFAULT '',
  -- What the merchant wrote beside a place: `by the window`.
  note TEXT NOT NULL DEFAULT '',
  choice TEXT NOT NULL DEFAULT '' CHECK(choice IN ('','options','map','hours','nights')),
  -- A seat of a block (`blocks`), by the block's code, its row and its number there. Such a
  -- row is made when a buyer first takes the seat, and forgotten when nobody has it: a
  -- stadium costs what is sold of it.
  block TEXT NOT NULL DEFAULT '',
  seat_row INTEGER,
  seat INTEGER,
  -- Which of the product's prices it is sold at (see `prices`).
  tier TEXT NOT NULL DEFAULT '',
  -- Its place in the tab, which is the order the storefront lists products in.
  position INTEGER NOT NULL DEFAULT 0,
  title TEXT NOT NULL,
  description TEXT NOT NULL,
  -- What buying it grants the order's access key: NULL (nothing), `lifetime`, or a
  -- period such as `1 month`.
  access TEXT,
  -- When it takes place, as the merchant wrote it (a wall clock, no time zone), and what
  -- else is to know of it: `[{"name","value"}]`.
  held_at INTEGER,
  details_json TEXT NOT NULL DEFAULT '[]',
  -- The sections it is in, by slug, and the tags it is found by within them.
  sections_json TEXT NOT NULL DEFAULT '[]',
  -- Its address, `/{section}/{slug}`: the first of its sections, and its own name there. Empty
  -- for a choice, and for a post's own product: the post has the address.
  section TEXT NOT NULL DEFAULT '',
  slug TEXT NOT NULL DEFAULT '',
  tags_json TEXT NOT NULL DEFAULT '[]',
  -- What a campaign is to raise: `{"amount","unit"}`. What it raised is in `pledges`.
  goal_json TEXT,
  -- Whether its orders are paid to one address, the product's own, or each to its own.
  address TEXT NOT NULL DEFAULT 'product' CHECK(address IN ('product','order')),
  -- The product's media references, as written by `Reference`: `drive:<ID>` or a link.
  images_json TEXT NOT NULL DEFAULT '[]',
  -- The sale window, as the Products tab's From and Until (NULL: no limit). Before `sale_from`
  -- the product is listed but can't be bought, from `sale_until` on it is not listed. A
  -- time has a `sale_until` of its own: it can't be bought once it has come.
  sale_from INTEGER,
  sale_until INTEGER,
  -- What the buyer is asked before adding it to the bag: `[{"text","required"}]`.
  questions_json TEXT NOT NULL DEFAULT '[]',
  -- How many are sold in all (Stock). With a period, how many keys may hold it at once
  -- (Seats), and the keys holding it count against it instead of `sold`. NULL: no limit.
  capacity INTEGER CHECK(capacity>=0),
  reserved INTEGER NOT NULL DEFAULT 0 CHECK(reserved>=0),
  sold INTEGER NOT NULL DEFAULT 0 CHECK(sold>=0),
  -- Codes of its pool held for orders in checkout.
  codes_reserved INTEGER NOT NULL DEFAULT 0 CHECK(codes_reserved>=0),
  active INTEGER NOT NULL DEFAULT 1 CHECK(active IN (0,1)),
  delivery_ciphertext TEXT NOT NULL,
  -- The media references of the files its buyers get, sealed like the delivery. NULL: none.
  files_ciphertext TEXT,
  source_revision INTEGER NOT NULL,
  -- Of everything the source says of it: an unchanged product is left as it is.
  digest BLOB,
  PRIMARY KEY(store_id,sku),
  CHECK(parent IS NULL OR choice=''),
  CHECK((block='')=(seat IS NULL) AND (block='')=(seat_row IS NULL) AND (block='' OR parent IS NOT NULL)),
  CHECK(capacity>=reserved+CASE WHEN access IS NULL OR access='lifetime' THEN sold ELSE 0 END),
  CHECK(sale_until IS NULL OR sale_from IS NULL OR sale_until>sale_from)
);

CREATE INDEX product_address ON products(store_id,section,slug) WHERE section<>'';
CREATE INDEX product_choices ON products(store_id,parent,block,position) WHERE parent IS NOT NULL;
-- Seats that may be nobody's.
CREATE INDEX product_seats ON products(store_id,sku) WHERE block<>'' AND sold=0 AND reserved=0;
-- Times that have come, to be forgotten when nobody bought them.
CREATE INDEX product_past ON products(sale_until) WHERE parent IS NOT NULL AND active=0 AND sale_until IS NOT NULL;
-- What a product costs, by tier: `''` for the product itself (for one with choices, the
-- lowest, shown as `from`), and one for each other price its options or places have. Rates
-- change these often and the products never.
CREATE TABLE prices (
  store_id TEXT NOT NULL,
  sku TEXT NOT NULL,
  tier TEXT NOT NULL,
  position INTEGER NOT NULL DEFAULT 0,
  -- The first price as the merchant wrote it, for display: `$25`, `25 USDC`.
  price TEXT NOT NULL,
  -- That price without its unit.
  amount TEXT NOT NULL,
  payments_json TEXT NOT NULL,
  PRIMARY KEY(store_id,sku,tier),
  FOREIGN KEY(store_id,sku) REFERENCES products(store_id,sku)
);
-- The blocks of seats on a product's map: rows of seats drawn as one cell, for a hall too
-- large to draw seat by seat.
CREATE TABLE blocks (
  store_id TEXT NOT NULL,
  sku TEXT NOT NULL,
  -- What the SKUs of its seats begin with, after the product's: `match~101.5.12`.
  code TEXT NOT NULL,
  position INTEGER NOT NULL,
  name TEXT NOT NULL,
  note TEXT NOT NULL DEFAULT '',
  -- Which of the product's prices its seats are sold at, and what each grants.
  tier TEXT NOT NULL,
  access TEXT,
  rows INTEGER NOT NULL CHECK(rows>0),
  -- The seats of a row, and how the aisles divide them: `[3,3]`.
  seats INTEGER NOT NULL CHECK(seats>0),
  groups_json TEXT NOT NULL,
  PRIMARY KEY(store_id,sku,code),
  FOREIGN KEY(store_id,sku) REFERENCES products(store_id,sku)
);
-- How the places of a product with a map are laid out: the grid as last read. For one sold
-- by time, how long each is and by which clock.
CREATE TABLE maps (
  store_id TEXT NOT NULL,
  sku TEXT NOT NULL,
  grid_json TEXT NOT NULL,
  PRIMARY KEY(store_id,sku),
  FOREIGN KEY(store_id,sku) REFERENCES products(store_id,sku)
);

CREATE TABLE customers (
  store_id TEXT NOT NULL REFERENCES stores(id),
  id_hash BLOB NOT NULL,
  created_at INTEGER NOT NULL,
  -- When the customer last came back (refreshed once a day at most): a customer nobody
  -- has seen for a while, with no order, is forgotten along with the bag.
  seen_at INTEGER NOT NULL DEFAULT (unixepoch()),
  -- The access key the customer's bag buys for (from a seller's link, or the last one
  -- Stor issued them): its hash, and the key sealed to this customer.
  access_hash BLOB,
  access_ciphertext TEXT,
  -- When the bag took that key: the browsers that took it last keep it (`devices_per_key`).
  access_at INTEGER,
  PRIMARY KEY(store_id,id_hash),
  CHECK((access_hash IS NULL)=(access_ciphertext IS NULL)),
  CHECK((access_hash IS NULL)=(access_at IS NULL))
);
CREATE INDEX customer_access ON customers(store_id,access_hash,access_at) WHERE access_hash IS NOT NULL;
CREATE INDEX customer_seen ON customers(seen_at);

CREATE TABLE carts (
  store_id TEXT NOT NULL,
  customer_hash BLOB NOT NULL,
  sku TEXT NOT NULL,
  quantity INTEGER NOT NULL CHECK(quantity BETWEEN 1 AND 10000),
  -- The buyer's answers to the product's questions, sealed, and a hash of the questions
  -- they answered: a changed question set makes them void.
  answers_ciphertext TEXT,
  questions_hash BLOB,
  PRIMARY KEY(store_id,customer_hash,sku),
  CHECK((answers_ciphertext IS NULL)=(questions_hash IS NULL)),
  FOREIGN KEY(store_id,customer_hash) REFERENCES customers(store_id,id_hash),
  FOREIGN KEY(store_id,sku) REFERENCES products(store_id,sku)
);

-- The payment server and key from the source's Payments tab. A changed URL or KEY is a
-- new connection; a retired one keeps its webhook secret for its orders' late events.
CREATE TABLE connections (
  store_id TEXT NOT NULL REFERENCES stores(id),
  id TEXT NOT NULL,
  origin TEXT NOT NULL,
  -- The project the key belongs to, as the server identifies it.
  project_id TEXT NOT NULL,
  key_hash BLOB NOT NULL,
  access_ciphertext TEXT NOT NULL,
  webhook_id TEXT NOT NULL,
  webhook_ciphertext TEXT NOT NULL,
  hook_id TEXT NOT NULL UNIQUE,
  status TEXT NOT NULL CHECK(status IN ('active','retired')),
  view_json TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  -- When `view_json` was read from the server: it is read again after a while, not at
  -- every sync of every store.
  viewed_at INTEGER NOT NULL DEFAULT 0,
  -- Why the server took no new order when last refused (quota, capacity, disk), and
  -- when: shown on the source's status line. Cleared by the next order it takes.
  refusal TEXT,
  refused_at INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(store_id,id)
);
CREATE UNIQUE INDEX one_active_connection ON connections(store_id) WHERE status='active';

CREATE TABLE orders (
  store_id TEXT NOT NULL,
  id TEXT NOT NULL,
  customer_hash BLOB NOT NULL,
  connection_id TEXT NOT NULL,
  -- What the payment server knows its address by: the order's own ID, or with a `shared`
  -- address the product's (`shop.sku`) or the store's (`shop`, for several products paid
  -- together). Orders at a shared address are told apart by their exact amount.
  reference TEXT NOT NULL,
  shared INTEGER NOT NULL DEFAULT 0 CHECK(shared IN (0,1)),
  status TEXT NOT NULL CHECK(status IN ('creating','awaiting_payment','partial','seen','delivered','expired','late_payment','manual_review','failed')),
  -- What it is to be paid with, and how much exactly. The buyer may change it until something
  -- is paid (see `order_quotes`).
  chain TEXT NOT NULL,
  asset TEXT NOT NULL,
  expected_amount TEXT NOT NULL,
  -- What was bought, each line with its price in every token it takes (`amounts`): those
  -- prices hold for the order's window, whatever the rates or the sheet do meanwhile.
  items_json TEXT NOT NULL,
  delivery_ciphertext TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  transaction_id TEXT,
  -- The key the order grants access to, when one of its lines grants access.
  access_hash BLOB,
  access_ciphertext TEXT,
  -- The buyer's answers to the products' questions, sealed with the order.
  answers_ciphertext TEXT,
  -- The codes taken from the products' pools when the payment confirmed, sealed.
  codes_ciphertext TEXT,
  -- When the order must be looked at again without a new transfer (just after its
  -- deadline, then at its hold end, see `src/commerce/rules.rs`): NULL when only a webhook
  -- can change it, which keeps it out of `order_deadline`.
  due_at INTEGER,
  PRIMARY KEY(store_id,id),
  CHECK((access_hash IS NULL)=(access_ciphertext IS NULL)),
  FOREIGN KEY(store_id,customer_hash) REFERENCES customers(store_id,id_hash),
  FOREIGN KEY(store_id,connection_id) REFERENCES connections(store_id,id)
);
-- What each worker or request looks orders up by.
CREATE INDEX order_deadline ON orders(due_at) WHERE due_at IS NOT NULL;
CREATE INDEX order_mapping ON orders(created_at) WHERE status='creating';
CREATE INDEX order_dead ON orders(expires_at) WHERE status IN ('expired','failed');
-- Which order an address of its own is for.
CREATE INDEX order_reference ON orders(store_id,reference) WHERE shared=0;
CREATE INDEX order_customer ON orders(store_id,customer_hash);
CREATE INDEX order_access ON orders(store_id,access_hash) WHERE access_hash IS NOT NULL;
CREATE TRIGGER immutable_order BEFORE UPDATE OF store_id,id,customer_hash,connection_id,reference,shared,items_json,delivery_ciphertext,access_hash,access_ciphertext,answers_ciphertext ON orders
BEGIN SELECT RAISE(ABORT,'immutable_order'); END;
CREATE TRIGGER immutable_codes BEFORE UPDATE OF codes_ciphertext ON orders
WHEN OLD.codes_ciphertext IS NOT NULL
BEGIN SELECT RAISE(ABORT,'immutable_codes'); END;

-- What is paid is paid: from the first payment on, an order stays with its token.
CREATE TRIGGER immutable_payment_method BEFORE UPDATE OF chain,asset,expected_amount ON orders
WHEN EXISTS(SELECT 1 FROM payments WHERE store_id=OLD.store_id AND order_id=OLD.id)
BEGIN SELECT RAISE(ABORT,'immutable_payment_method'); END;

-- Every amount an order has asked for, one for each token its buyer picked. All of them stay
-- payable: a payment sent just before the buyer changed their mind still pays the order,
-- which then goes back to that token. Written by the triggers below alone.
CREATE TABLE order_quotes (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  asset TEXT NOT NULL,
  chain TEXT NOT NULL,
  -- The order's own reference.
  reference TEXT NOT NULL,
  amount TEXT NOT NULL,
  -- Whether the order can still be paid.
  open INTEGER NOT NULL CHECK(open IN (0,1)),
  PRIMARY KEY(store_id,order_id,asset),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);
-- Which order a payment is for, and which amounts a shared address has seen used.
CREATE INDEX quote_amount ON order_quotes(store_id,reference,asset,amount);
-- Two open orders never wait for the same amount at the same address.
CREATE UNIQUE INDEX quote_open_amount ON order_quotes(store_id,reference,asset,amount) WHERE open=1;
CREATE TRIGGER quote_first AFTER INSERT ON orders
BEGIN
  INSERT INTO order_quotes(store_id,order_id,asset,chain,reference,amount,open)
  VALUES(NEW.store_id,NEW.id,NEW.asset,NEW.chain,NEW.reference,NEW.expected_amount,
         NEW.status IN ('creating','awaiting_payment','partial','seen'));
END;
CREATE TRIGGER quote_next AFTER UPDATE OF asset ON orders WHEN NEW.asset<>OLD.asset
BEGIN
  INSERT INTO order_quotes(store_id,order_id,asset,chain,reference,amount,open)
  VALUES(NEW.store_id,NEW.id,NEW.asset,NEW.chain,NEW.reference,NEW.expected_amount,
         NEW.status IN ('creating','awaiting_payment','partial','seen'))
  ON CONFLICT(store_id,order_id,asset) DO NOTHING;
END;
CREATE TRIGGER quote_status AFTER UPDATE OF status ON orders
WHEN (NEW.status IN ('creating','awaiting_payment','partial','seen'))<>(OLD.status IN ('creating','awaiting_payment','partial','seen'))
BEGIN
  UPDATE order_quotes SET open=NEW.status IN ('creating','awaiting_payment','partial','seen')
  WHERE store_id=NEW.store_id AND order_id=NEW.id;
END;

-- What each delivered order gave to a campaign, in the unit of its goal: the listed price of
-- what was bought, so a sum in many tokens needs no rate. Counted once, as the order is
-- delivered.
CREATE TABLE pledges (
  store_id TEXT NOT NULL,
  sku TEXT NOT NULL,
  order_id TEXT NOT NULL,
  amount REAL NOT NULL,
  PRIMARY KEY(store_id,sku,order_id),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);
CREATE TRIGGER pledge_order AFTER UPDATE OF status ON orders
WHEN NEW.status='delivered' AND OLD.status<>'delivered'
BEGIN
  INSERT INTO pledges(store_id,sku,order_id,amount)
  SELECT NEW.store_id,COALESCE(json_extract(value,'$.parent'),json_extract(value,'$.sku')),NEW.id,
         SUM(CAST(json_extract(value,'$.listed') AS REAL)*json_extract(value,'$.quantity'))
  FROM json_each(CASE WHEN json_valid(NEW.items_json) THEN NEW.items_json ELSE '[]' END)
  WHERE json_extract(value,'$.kind')='campaign' GROUP BY 2
  ON CONFLICT DO NOTHING;
END;

-- The order's payment addresses, one per chain the payment server watches for it, written
-- as the order leaves `creating`. They may differ between chains: a transfer counts only
-- at the address of its own chain.
CREATE TABLE order_addresses (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  chain TEXT NOT NULL,
  address TEXT NOT NULL,
  PRIMARY KEY(store_id,order_id,chain),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);
CREATE TRIGGER immutable_address BEFORE UPDATE ON order_addresses
BEGIN SELECT RAISE(ABORT,'immutable_address'); END;

CREATE TABLE payments (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  transfer TEXT NOT NULL,
  amount TEXT NOT NULL,
  -- The payer's address, when the payment server says whom the transfer came from.
  payer TEXT,
  confirmed INTEGER NOT NULL CHECK(confirmed IN (0,1)),
  -- The time of the block it is in: what says whether it was in time.
  block_time INTEGER NOT NULL,
  PRIMARY KEY(store_id,order_id,transfer),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);
CREATE INDEX payment_transfer ON payments(store_id,transfer);

-- What reached a shared address and fits no order there: another amount than any asked
-- for, or a payment made without an order. Nobody is credited. Once confirmed the seller
-- is told (Orders row and `payment.unclaimed` event), to refund it or to give access.
CREATE TABLE unclaimed_payments (
  store_id TEXT NOT NULL,
  connection_id TEXT NOT NULL,
  transfer TEXT NOT NULL,
  reference TEXT NOT NULL,
  chain TEXT NOT NULL,
  asset TEXT NOT NULL,
  address TEXT NOT NULL,
  amount TEXT NOT NULL,
  transaction_id TEXT NOT NULL,
  payer TEXT,
  confirmed INTEGER NOT NULL CHECK(confirmed IN (0,1)),
  block_time INTEGER NOT NULL,
  -- When its Orders row is tried next, until it is written.
  next_attempt INTEGER NOT NULL DEFAULT 0,
  written_at INTEGER,
  PRIMARY KEY(store_id,transfer),
  FOREIGN KEY(store_id,connection_id) REFERENCES connections(store_id,id)
);
CREATE INDEX unclaimed_due ON unclaimed_payments(store_id,next_attempt) WHERE confirmed=1 AND written_at IS NULL;

-- What reached an order's addresses in another token or on another network than the order
-- ever asked for, or in a second one. It counts toward nothing and never blocks the order: a correct payment still
-- pays it. Once one is confirmed the seller is told (Orders row and `order.stray_payment`
-- event, see the triggers below) to refund it. Kept apart from `payments` so no total can add it up.
CREATE TABLE stray_payments (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  transfer TEXT NOT NULL,
  chain TEXT NOT NULL,
  asset TEXT NOT NULL,
  amount TEXT NOT NULL,
  -- The transaction that carried it, for the seller's refund.
  transaction_id TEXT NOT NULL,
  payer TEXT,
  confirmed INTEGER NOT NULL CHECK(confirmed IN (0,1)),
  -- The time of the block it is in: what says whether it was in time.
  block_time INTEGER NOT NULL,
  PRIMARY KEY(store_id,order_id,transfer),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);

CREATE TABLE allocations (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  sku TEXT NOT NULL,
  -- Units of stock. A renewal takes none.
  quantity INTEGER NOT NULL CHECK(quantity>=0),
  -- Codes of the product's pool: one per delivery (see `code_pool`).
  codes INTEGER NOT NULL DEFAULT 0 CHECK(codes>=0),
  state TEXT NOT NULL CHECK(state IN ('reserved','sold','released')),
  -- A unit of a product with a period: once sold, the key's access holds it, not `sold`.
  seat INTEGER NOT NULL DEFAULT 0 CHECK(seat IN (0,1)),
  PRIMARY KEY(store_id,order_id,sku),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id),
  FOREIGN KEY(store_id,sku) REFERENCES products(store_id,sku),
  CHECK(quantity>0 OR codes>0)
);

-- Webhooks taken in, to answer a repeat without doing anything twice. Applying a transfer
-- is idempotent anyway, so a row is forgotten once the server has stopped retrying.
CREATE TABLE received_events (
  store_id TEXT NOT NULL,
  connection_id TEXT NOT NULL,
  id TEXT NOT NULL,
  body_hash BLOB NOT NULL,
  received_at INTEGER NOT NULL,
  PRIMARY KEY(store_id,connection_id,id),
  FOREIGN KEY(store_id,connection_id) REFERENCES connections(store_id,id)
);
CREATE INDEX received_age ON received_events(received_at);

-- Orders waiting to be appended to the source's Orders tab, one row for each status
-- worth a line there: paid, paid late, or waiting for the merchant; and one for each
-- confirmed stray payment (`transfer` names it, empty for the statuses).
CREATE TABLE sales_outbox (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('delivered','late_payment','manual_review','stray_payment')),
  transfer TEXT NOT NULL DEFAULT '',
  next_attempt INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(store_id,order_id,status,transfer),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);
CREATE INDEX sales_due ON sales_outbox(store_id,next_attempt);
CREATE TRIGGER sales_order_status AFTER UPDATE OF status ON orders
WHEN NEW.status IN ('delivered','late_payment','manual_review') AND NEW.status<>OLD.status
BEGIN
  INSERT INTO sales_outbox(store_id,order_id,status) VALUES(NEW.store_id,NEW.id,NEW.status) ON CONFLICT DO NOTHING;
END;
-- A stray payment is flagged once, when it confirms (a transfer that is only seen can still be taken back).
CREATE TRIGGER sales_stray_new AFTER INSERT ON stray_payments WHEN NEW.confirmed=1
BEGIN
  INSERT INTO sales_outbox(store_id,order_id,status,transfer) VALUES(NEW.store_id,NEW.order_id,'stray_payment',NEW.transfer) ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER sales_stray_confirmed AFTER UPDATE OF confirmed ON stray_payments WHEN NEW.confirmed=1 AND OLD.confirmed=0
BEGIN
  INSERT INTO sales_outbox(store_id,order_id,status,transfer) VALUES(NEW.store_id,NEW.order_id,'stray_payment',NEW.transfer) ON CONFLICT DO NOTHING;
END;

-- What the store's own systems are told, in the order it happened: queued with the status
-- change, and only for a store that has an events URL then. The payload is made when it is
-- sent, from the order. A row that can't be delivered within a day, or can't be read, is
-- kept as `failed` for a while, then forgotten. When to try again is the store's
-- (`stores.events_after`), not each row's: one failing endpoint costs one attempt a
-- backoff, however long its queue.
CREATE TABLE event_outbox (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL UNIQUE DEFAULT ('evt_'||lower(hex(randomblob(16)))),
  store_id TEXT NOT NULL,
  -- NULL for a `payment.unclaimed`, which is no order's.
  order_id TEXT,
  type TEXT NOT NULL CHECK(type IN ('order.paid','order.late_payment','order.manual_review','order.stray_payment','payment.unclaimed')),
  -- The payment an `order.stray_payment` or `payment.unclaimed` is about, empty for the others.
  transfer TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL DEFAULT (unixepoch()),
  attempts INTEGER NOT NULL DEFAULT 0,
  -- The HTTP status of the last attempt (NULL: none, or no answer).
  last_status INTEGER,
  failed_at INTEGER,
  UNIQUE(store_id,order_id,type,transfer),
  CHECK((order_id IS NULL)=(type='payment.unclaimed')),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);
CREATE INDEX event_queue ON event_outbox(store_id,seq) WHERE failed_at IS NULL;
CREATE INDEX event_failed ON event_outbox(failed_at) WHERE failed_at IS NOT NULL;
CREATE TRIGGER event_order_status AFTER UPDATE OF status ON orders
WHEN NEW.status IN ('delivered','late_payment','manual_review') AND NEW.status<>OLD.status
BEGIN
  INSERT INTO event_outbox(store_id,order_id,type)
  SELECT NEW.store_id,NEW.id,CASE NEW.status WHEN 'delivered' THEN 'order.paid' ELSE 'order.'||NEW.status END
  FROM stores WHERE id=NEW.store_id AND events_url IS NOT NULL
  ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER event_stray_new AFTER INSERT ON stray_payments WHEN NEW.confirmed=1
BEGIN
  INSERT INTO event_outbox(store_id,order_id,type,transfer)
  SELECT NEW.store_id,NEW.order_id,'order.stray_payment',NEW.transfer
  FROM stores WHERE id=NEW.store_id AND events_url IS NOT NULL
  ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER event_stray_confirmed AFTER UPDATE OF confirmed ON stray_payments WHEN NEW.confirmed=1 AND OLD.confirmed=0
BEGIN
  INSERT INTO event_outbox(store_id,order_id,type,transfer)
  SELECT NEW.store_id,NEW.order_id,'order.stray_payment',NEW.transfer
  FROM stores WHERE id=NEW.store_id AND events_url IS NOT NULL
  ON CONFLICT DO NOTHING;
END;
CREATE TRIGGER event_unclaimed_new AFTER INSERT ON unclaimed_payments WHEN NEW.confirmed=1
BEGIN
  INSERT INTO event_outbox(store_id,type,transfer)
  SELECT NEW.store_id,'payment.unclaimed',NEW.transfer
  FROM stores WHERE id=NEW.store_id AND events_url IS NOT NULL;
END;
CREATE TRIGGER event_unclaimed_confirmed AFTER UPDATE OF confirmed ON unclaimed_payments WHEN NEW.confirmed=1 AND OLD.confirmed=0
BEGIN
  INSERT INTO event_outbox(store_id,type,transfer)
  SELECT NEW.store_id,'payment.unclaimed',NEW.transfer
  FROM stores WHERE id=NEW.store_id AND events_url IS NOT NULL;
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
CREATE INDEX access_outbox_due ON access_outbox(store_id,next_attempt) WHERE appended_at IS NULL;

-- Every grant in effect: the tab as last read, and what paid orders granted since.
CREATE VIEW access_effective AS
SELECT store_id,key_hash,sku,starts_at,ends_at FROM access_grants
UNION ALL
SELECT o.store_id,o.key_hash,o.sku,o.starts_at,o.ends_at FROM access_outbox o
JOIN stores s ON s.id=o.store_id
WHERE o.appended_at IS NULL OR o.appended_at>=s.access_read_at;

-- What is taken of each product, and what its Stock or Seats allow now (NULL: no limit). A
-- product with a period counts the keys holding it (until their access ends) instead of
-- the units sold.
CREATE VIEW stock_left AS
SELECT store_id,sku,taken,MAX(0,capacity-reserved-taken) AS available
FROM (SELECT p.store_id,p.sku,p.capacity,p.reserved,CASE
  WHEN p.access IS NULL OR p.access='lifetime' THEN p.sold
  ELSE (SELECT COUNT(DISTINCT e.key_hash) FROM access_effective e
        WHERE e.store_id=p.store_id AND e.sku=p.sku AND (e.ends_at IS NULL OR e.ends_at>unixepoch()))
END AS taken FROM products p);

-- The Codes tab as last read: one row per code, found by a keyed hash and kept sealed.
-- `order_id` is the tab's Order cell: empty for a free code. Free codes go out in the
-- order of their `row`.
CREATE TABLE codes (
  store_id TEXT NOT NULL REFERENCES stores(id),
  hash BLOB NOT NULL,
  sku TEXT NOT NULL,
  row INTEGER NOT NULL,
  ciphertext TEXT NOT NULL,
  order_id TEXT NOT NULL DEFAULT '',
  PRIMARY KEY(store_id,hash)
);
-- Covers both the free codes in the order they go out and their count.
CREATE INDEX code_sku ON codes(store_id,sku,order_id,row);

-- Codes assigned to paid orders, to be written into the tab's Order cell. Until a read
-- that began after the write (see stores.codes_read_at) has seen it, the code stays taken
-- from Stor's own record, and the tab's Order cell isn't relied on.
CREATE TABLE code_outbox (
  store_id TEXT NOT NULL,
  order_id TEXT NOT NULL,
  sku TEXT NOT NULL,
  hash BLOB NOT NULL,
  next_attempt INTEGER NOT NULL DEFAULT 0,
  written_at INTEGER,
  PRIMARY KEY(store_id,hash),
  FOREIGN KEY(store_id,order_id) REFERENCES orders(store_id,id)
);
CREATE INDEX code_outbox_order ON code_outbox(store_id,order_id);
CREATE INDEX code_outbox_due ON code_outbox(store_id,next_attempt) WHERE written_at IS NULL;

-- The free codes of each product that has any, used or not: those the tab lists with no
-- order, less the ones Stor assigned that the tab doesn't show yet, and less the ones held
-- for orders in checkout. The options and places of a product draw from its one pool. With
-- no Codes tab there are none, so such a product is never sold without one.
CREATE VIEW code_pool AS
SELECT p.store_id,p.sku,CASE WHEN s.codes_tab IS NULL THEN 0 ELSE MAX(0,
  (SELECT COUNT(*) FROM codes c
   WHERE c.store_id=p.store_id AND c.sku=COALESCE(p.parent,p.sku) AND c.order_id=''
     AND NOT EXISTS(SELECT 1 FROM code_outbox o
                    WHERE o.store_id=c.store_id AND o.hash=c.hash
                      AND (o.written_at IS NULL OR o.written_at>=s.codes_read_at)))
  -(SELECT q.codes_reserved FROM products q
    WHERE q.store_id=p.store_id AND q.sku=COALESCE(p.parent,p.sku))) END AS free
FROM products p JOIN stores s ON s.id=p.store_id
WHERE EXISTS(SELECT 1 FROM codes c WHERE c.store_id=p.store_id AND c.sku=COALESCE(p.parent,p.sku));

-- What can be bought of each product now (NULL: no limit): what Stock or Seats allow, or
-- when it has a pool of codes, the smaller of that and the free codes (`pooled`, NULL
-- without codes).
CREATE VIEW stock AS
SELECT l.store_id,l.sku,l.taken,
       MIN(COALESCE(l.available,c.free),COALESCE(c.free,l.available)) AS available,
       c.free AS pooled
FROM stock_left l LEFT JOIN code_pool c ON c.store_id=l.store_id AND c.sku=l.sku;

-- What the choices of a product have together: how many there are and how many can still be
-- bought, what is taken, and what is left (NULL when one of them has no limit). Codes are
-- the product's, so no more is left than it has free.
-- A block counts all its seats, less the ones somebody has.
CREATE VIEW choice_stock AS
SELECT store_id,sku,SUM(total) AS total,
       CASE WHEN MAX(pooled)=0 THEN 0 ELSE SUM(open) END AS open,SUM(taken) AS taken,
       CASE WHEN SUM(available IS NULL)>0 THEN NULL
            ELSE MIN(SUM(available),COALESCE(MAX(pooled),SUM(available))) END AS available
FROM (
  SELECT c.store_id,c.parent AS sku,1 AS total,s.available IS NULL OR s.available>0 AS open,
         s.taken,s.available,s.pooled
  FROM products c JOIN stock s ON s.store_id=c.store_id AND s.sku=c.sku
  WHERE c.parent IS NOT NULL AND c.block='' AND c.active=1
  UNION ALL
  SELECT b.store_id,b.sku,b.rows*b.seats,b.rows*b.seats,0,b.rows*b.seats,p.free
  FROM blocks b LEFT JOIN code_pool p ON p.store_id=b.store_id AND p.sku=b.sku
  UNION ALL
  SELECT c.store_id,c.parent,0,-(l.available<=0),l.taken,-(l.available<=0),NULL
  FROM products c JOIN stock_left l ON l.store_id=c.store_id AND l.sku=c.sku
  WHERE c.parent IS NOT NULL AND c.block<>'' AND c.active=1
)
GROUP BY store_id,sku;

-- The Drive files the source's Products and Posts tabs name, as last read: what each is,
-- learnt once from Drive when a row first named it. Stor keeps no file. A media link is
-- served only for a file listed here.
CREATE TABLE media (
  store_id TEXT NOT NULL REFERENCES stores(id),
  file_id TEXT NOT NULL,
  tab TEXT NOT NULL CHECK(tab IN ('products','posts')),
  mime_type TEXT NOT NULL,
  name TEXT NOT NULL,
  PRIMARY KEY(store_id,file_id,tab)
);

-- The source's Posts tab, as last read: one row per post that has a Publish date.
CREATE TABLE posts (
  store_id TEXT NOT NULL REFERENCES stores(id),
  id TEXT NOT NULL,
  -- The section it is in, by slug, and its place in the tab: a course is read in that order.
  section TEXT NOT NULL,
  -- What its address ends with: `/{section}/{slug}`.
  slug TEXT NOT NULL,
  position INTEGER NOT NULL,
  -- When it appears.
  published_at INTEGER NOT NULL,
  -- When its row last changed.
  updated_at INTEGER NOT NULL,
  -- What anyone may see of it, locked or not: `{"title","teaser","chapter",
  -- "preview","layout","media","words"}`.
  summary_json TEXT NOT NULL,
  -- Its body and media, sealed like a delivery.
  sealed TEXT NOT NULL,
  -- Of everything above: an unchanged post is left as it is.
  digest BLOB NOT NULL,
  PRIMARY KEY(store_id,id)
);
CREATE INDEX posts_newest ON posts(store_id,published_at DESC,id DESC);
CREATE INDEX posts_section ON posts(store_id,section,published_at DESC,id DESC);
CREATE INDEX posts_address ON posts(store_id,section,slug);
-- Where products and posts were before the merchant moved or renamed them: a link to an old
-- address leads to the new one, unless something else stands there now. `item` is the SKU or
-- the post's ID, whoever had the address last.
CREATE TABLE former_addresses (
  store_id TEXT NOT NULL REFERENCES stores(id),
  section TEXT NOT NULL,
  slug TEXT NOT NULL,
  item TEXT NOT NULL,
  PRIMARY KEY(store_id,section,slug)
);
CREATE TRIGGER product_moved AFTER UPDATE OF section,slug ON products
WHEN OLD.section<>'' AND (NEW.section<>OLD.section OR NEW.slug<>OLD.slug)
BEGIN
  INSERT INTO former_addresses(store_id,section,slug,item) VALUES(OLD.store_id,OLD.section,OLD.slug,OLD.sku)
  ON CONFLICT(store_id,section,slug) DO UPDATE SET item=excluded.item;
END;
CREATE TRIGGER post_moved AFTER UPDATE OF section,slug ON posts
WHEN NEW.section<>OLD.section OR NEW.slug<>OLD.slug
BEGIN
  INSERT INTO former_addresses(store_id,section,slug,item) VALUES(OLD.store_id,OLD.section,OLD.slug,OLD.id)
  ON CONFLICT(store_id,section,slug) DO UPDATE SET item=excluded.item;
END;
-- What opens a post: SKUs (its own ID, when it has a price), orders (`ord_…`) and `members`
-- (any subscription). Holding one of them is enough. A post with none is for everyone.
CREATE TABLE post_access (
  store_id TEXT NOT NULL,
  post_id TEXT NOT NULL,
  requirement TEXT NOT NULL,
  PRIMARY KEY(store_id,post_id,requirement),
  FOREIGN KEY(store_id,post_id) REFERENCES posts(store_id,id) ON DELETE CASCADE
);
CREATE INDEX post_access_requirement ON post_access(store_id,requirement);

-- Anti-abuse records, forgotten once they expire.
CREATE TABLE altcha_replay (
  fingerprint BLOB PRIMARY KEY,
  purpose TEXT NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE INDEX altcha_expiry ON altcha_replay(expires_at);
CREATE TABLE rate_limits (
  identity BLOB NOT NULL,
  bucket TEXT NOT NULL,
  window INTEGER NOT NULL,
  count INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  PRIMARY KEY(identity,bucket,window)
);
CREATE INDEX rate_limit_expiry ON rate_limits(expires_at);
