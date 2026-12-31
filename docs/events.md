---
title: Events
description: Signed requests from Stor to your own systems when an order is paid or needs you.
---

# Events

Stor can tell your own systems what happens to your orders. It implements no Telegram,
Discord or email: it sends one signed JSON request to an address you own, and whatever
you connect there (a bot, a mailer, a script, a workflow tool) takes it from there.

## Turn it on

In the sheet's **Payments** tab:

| Setting | Value |
|---|---|
| `EVENTS` | An HTTPS address of yours, e.g. `https://hooks.example.com/stor` |
| `EVENTS SECRET` | Stor fills it in the first time it reads `EVENTS`: `whsec_` and 32 random bytes in base64url |

The address must be HTTPS on port 443 and a public one (see [Delivery](#delivery)). A
mistake is on the `STATUS` line (`Error: Payments row 5: EVENTS must use port 443`), and
the last good settings stay. Clear `EVENTS` to stop: what was waiting is given up on. Clear
`EVENTS SECRET` to get a new secret. A secret you write yourself is used if it has the
same form. Events are queued only while `EVENTS` is set, so an order paid before it was
set is never sent.

## Events

| Type | When | `order.status` |
|---|---|---|
| `order.paid` | The payment confirmed and the order was delivered | `delivered` |
| `order.late_payment` | A payment made in time confirmed with nothing left to deliver (stock or codes ran out, or a renewal's access was taken) | `late_payment` |
| `order.manual_review` | The order needs you: it was paid only after the deadline, in part or with a stray transfer alone, or a timely payment is still unconfirmed `seen_hold_hours` later. A timely confirmation can still deliver it (`order.paid` follows) | `manual_review` |
| `payment.unclaimed` | A payment to a product's [shared address](google-sheets.md#addresses) confirmed that no order asked for: refund it, or give access | none: it is no order's |
| `order.stray_payment` | A transfer in another token or on another network than the order asked for confirmed: refund it | whatever the order is (it carries on) |

An event is queued in the same moment the order's status changes (or the stray transfer
confirms), so none is lost between a payment and the request. A stray payment never
changes or blocks the order: the buyer can still pay it correctly, and then you also get
`order.paid`. Each stray transfer is its own event, and has its own Orders row (Status
`stray payment`, the Transaction to refund; no Stats table counts it).

## Payload

```json
{
  "id": "evt_6f1c2b0e8d4a4f7e9a3b2c5d7e9f1a2b",
  "type": "order.paid",
  "created_at": "2026-12-08T10:15:00Z",
  "store": "shop",
  "order": {
    "id": "ord_...",
    "status": "delivered",
    "created_at": "2026-12-08T10:00:12Z",
    "items": [
      {"sku": "ticket", "title": "Ticket", "quantity": 2, "access": null,
       "answers": [{"question": "Name on the ticket", "answer": "Ada"}]},
      {"sku": "pass", "title": "Pass", "quantity": 1, "access": "lifetime", "answers": []}
    ],
    "payment": {
      "chain": "eip155:1",
      "asset": "eip155:1/erc20:0xa0b8...eb48",
      "token": "USDC",
      "amount": "7",
      "amount_atomic": "7000000",
      "transaction": "0x...",
      "payers": ["0x..."]
    },
    "access_key": "key_..."
  }
}
```

- `amount` is the order's total in the token's unit, exactly; `amount_atomic` the same in
  its smallest unit. `transaction` is the confirmed transaction that settled the order, or
  `null` (an order left for review when a deadline passed may have none).
- `payers` lists the addresses the confirmed transfers came from, when the payment server
  said, else `[]`.
- `answers` are the buyer's answers to the product's `Ask` questions, `[]` when it asks
  nothing. `access` is the product's `Access` cell (`null`, `lifetime` or a period).
- `access_key` is the key the order granted, for `order.paid`; otherwise `null`. It is
  what an app or site passes to `GET /v1/access`, so treat it as a secret.
- **The buyer's codes and the delivery text are not in it.** They are the buyer's: you
  have them in the sheet (Delivery, Codes) and the buyer has them in their order.
- In an `order.stray_payment`, `order` also has a `stray_payment`: `{"chain","asset","token","amount",
  "amount_atomic","transaction","payer"}`, what arrived in its own token and network
  (`payer` is `null` when the payment server didn't say). `order.status` is the order's
  status when the event is sent, and `payment` still describes what the order asked for.
- `payment.unclaimed` has no `order` but a `payment`: `{"sku","chain","asset","token","amount",
  "amount_atomic","address","transaction","payer","paid_at"}`. `sku` is the product whose address it
  reached (`null`: the store's common one).
- The payload is made when it is sent, from the order as it was bought, so a retry sends
  the same body.

## Verify it

Every request has these headers:

| Header | Value |
|---|---|
| `Stor-Event-Id` | The event's `id`: use it to ignore one you already handled |
| `Stor-Timestamp` | Unix seconds when this attempt was made |
| `Stor-Signature` | `v1=` and the hex HMAC-SHA256 of `timestamp + "." + raw body`, keyed by the 32 bytes the secret holds |

This is the scheme Payroof signs its webhooks with. Verify the **raw** body before
parsing it, compare in constant time, and refuse a timestamp more than five minutes off.

Node.js:

```js
// Node 20+
import { createHmac, timingSafeEqual } from "node:crypto";

export function verify(secret, headers, rawBody) {
  const key = Buffer.from(secret.replace(/^whsec_/, ""), "base64url");
  const timestamp = headers["stor-timestamp"];
  if (Math.abs(Date.now() / 1000 - Number(timestamp)) > 300) return false;
  const expected = createHmac("sha256", key).update(`${timestamp}.${rawBody}`).digest("hex");
  const given = String(headers["stor-signature"]).replace(/^v1=/, "");
  return given.length === expected.length &&
    timingSafeEqual(Buffer.from(given), Buffer.from(expected));
}
```

Python:

```python
import base64, hashlib, hmac, time

def verify(secret: str, headers: dict, raw_body: bytes) -> bool:
    raw = secret.removeprefix("whsec_")
    key = base64.urlsafe_b64decode(raw + "=" * (-len(raw) % 4))
    timestamp = headers["Stor-Timestamp"]
    if abs(time.time() - int(timestamp)) > 300:
        return False
    expected = hmac.new(key, timestamp.encode() + b"." + raw_body, hashlib.sha256).hexdigest()
    return hmac.compare_digest(headers["Stor-Signature"].removeprefix("v1="), expected)
```

Answer `2xx` promptly (the request times out after 10 seconds) and do the work after
answering. Stor reads only the status, never the body.

## Delivery

- A request goes out within a couple of seconds of the event. Any `2xx` is acceptance;
  anything else, a timeout or a refused connection is a failure.
- **Retries** back off exponentially with jitter: 20 seconds after the first failure, then
  40, 80 and so on up to four hours (and up to a quarter more, at random) between attempts, until a day has passed since the event
  was queued. Then it is marked failed and not tried again. An event that can't be read at
  all is marked failed at once and blocks nothing behind it.
- Stores are independent: one store's slow or failing endpoint never delays another's.
  Within a store events go out oldest first, and a failed attempt leaves the whole store
  alone until its next retry, however many events wait (an endpoint that is down costs one
  request per backoff). Events are sent in the order they happened, but handle `id`s
  idempotently: an event can arrive twice, and `created_at` says which is newer.
- **Outbound safety**: the address must be HTTPS on port 443 and every address its name
  resolves to must be public (never a private, loopback, link-local or otherwise reserved
  one). The name is resolved for each attempt and the request connects only to what was
  checked. Redirects are not followed, no proxy is used, and TLS certificates are verified.
  A server in development mode (`development = true`) may also send to HTTP, other ports and
  private addresses.
- **Relay**: an operator may send events through a relay to hide Stor's address (`relay` in the
  [configuration](configuration.md)). The rules above, the signature and the retries stay the
  same: the relay checks the address and connects. If the relay fails, the event waits; it is
  never sent directly instead.
- The secret is kept sealed in Stor's database. Anyone who can read the sheet can read it,
  as with the payment `KEY`. A changed `EVENTS` or `EVENTS SECRET` applies to the events
  not yet sent too.

## Recipes

These are patterns, not features: Stor does the same thing for each, and you decide what
a paid order means.

**A bot that welcomes buyers.** Point `EVENTS` at a small service (or a workflow tool's
webhook). On `order.paid`, verify the signature, then send a message from a Telegram,
Discord, Slack or email account of yours: the order's `items`, the `answers` (a username
the product asked for with `Ask`), and what to do next. Stor sends no message itself and
holds no bot token.

**A paid group or channel.** Make the membership a product with a `Duration`, and ask the buyer
for their handle with `Ask`. On `order.paid` your service invites that handle (or adds them
to a group). To keep it paid, ask `GET /v1/access` with the order's `access_key` (see
[Access](access.md)) on a schedule and remove members whose answer is `active: false`, so a
subscription that lapsed, or access you revoked in the Access tab, ends the membership. The
same key opens the members' posts in [`GET /v1/posts`](http-api.md#posts): you can post
once, to the Posts tab, and let a group's pinned message link to it.

**Watching what needs you.** `order.manual_review`, `order.late_payment`,
`order.stray_payment` and `payment.unclaimed` are the ones only you can settle (a refund, a replacement, a payment
sent in the wrong token or on the wrong network). Route
them to a channel you read, with the order ID in the message: the payment itself is in
your wallet, and the order is in the Orders tab.
