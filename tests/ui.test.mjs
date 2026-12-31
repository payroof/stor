import test from "node:test";
import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import {
  formatAtomic,
  price,
  assetInfo,
  safeURL,
  orderAssets,
  deliveryGroups,
  paymentGroups,
  paymentOffers,
  cheapest,
  defaultAsset,
  networkTone,
  tokenTone,
  orderState,
  orderTone,
  countdown,
  progressPercent,
  resolveTheme,
  parseAccessFragment,
  parsePeriod,
  isPeriodic,
  formatDuration,
  accessLabel,
  accessLimit,
  keyTail,
  strayNotice,
} from "../web/ui.js";

test("prices retain all digits and known decimal precision", () => {
  assert.equal(formatAtomic("1000000000000000001", 18), "1.000000000000000001");
  assert.equal(formatAtomic("5000", 6), "0.005");
  assert.equal(formatAtomic("0", 18), "0");
  const maximum = (2n ** 256n - 1n).toString();
  assert.equal(formatAtomic(maximum, 0), maximum);
  for (const value of ["-1", "+1", "1e6", "NaN", "1,2", "١", "0.1"])
    assert.throws(() => formatAtomic(value, 6), value);
});
test("unknown token decimals never become a guessed human price", () => {
  assert.equal(price({ asset: "unknown", amount: "5000" }), "5000 units");
  const token = "eip155:31337/erc20:0x5fbdb2315678afecb367f032d93f642f64180aa3";
  assert.equal(
    price({ asset: token, amount: "25000000" }),
    "25000000 units of 0x5fbd…0aa3",
  );
  assert.equal(assetInfo(token).name, "Token 0x5fbd…0aa3");
  assert.equal(assetInfo(token).network, "Local Anvil");
  // ETH (coin type 60) has 18 decimals on every EVM chain: proven, not guessed.
  assert.equal(
    price({ asset: "eip155:31337/slip44:60", amount: "30000000000000000" }),
    "0.03 ETH",
  );
  assert.equal(
    price({ asset: "eip155:31337/slip44:966", amount: "5" }),
    "5 units",
  );
  assert.equal(
    price({ asset: "token", amount: "5000" }, [
      { id: "token", decimals: 6, symbol: "TEST" },
    ]),
    "0.005 TEST",
  );
  assert.deepEqual(orderAssets({ asset: "token", asset_display: null }), []);
  assert.deepEqual(orderAssets({ asset: "token" }), []);
});
test("store links cannot execute scripts or carry credentials", () => {
  for (const value of [
    "javascript:alert(1)",
    "data:text/html,test",
    "https://user:secret@example.com",
    "invalid",
  ])
    assert.equal(safeURL(value), null);
  assert.equal(
    safeURL("http://shop.stor.localhost:8081"),
    "http://shop.stor.localhost:8081/",
  );
});
test("delivery is grouped by purchased item, unit by unit", () => {
  const guide = { title: "Guide", quantity: 2 };
  const course = { title: "Course", quantity: 1 };
  assert.deepEqual(
    deliveryGroups({ items: [guide, course], delivery: ["g1", "g2", "c1"] }),
    [
      { item: guide, units: ["g1", "g2"] },
      { item: course, units: ["c1"] },
    ],
  );
  // Three months of a slot are one purchase: delivered once.
  const slot = { title: "Slot", quantity: 3, access: "1 month" };
  assert.deepEqual(deliveryGroups({ items: [slot, course], delivery: ["s1", "c1"] }), [
    { item: slot, units: ["s1"] },
    { item: course, units: ["c1"] },
  ]);
  assert.deepEqual(deliveryGroups({ delivery: ["unlabelled"] }), [
    { item: null, units: ["unlabelled"] },
  ]);
  assert.deepEqual(deliveryGroups({}), []);
  const one = { title: "One", quantity: 1 };
  assert.deepEqual(
    deliveryGroups({
      items: [{ title: "Skip", quantity: 0 }, one],
      delivery: ["one", "extra"],
    }),
    [
      { item: one, units: ["one"] },
      { item: null, units: ["extra"] },
    ],
  );
});
const L1 = "eip155:31337";
const L2 = "eip155:8453";
const assets = [
  { id: `${L1}/erc20:0xa`, symbol: "USDC", decimals: 6, network: "Anvil" },
  { id: `${L2}/erc20:0xb`, symbol: "USDC", decimals: 6, network: "Base" },
  { id: `${L1}/slip44:60`, symbol: "ETH", decimals: 18, network: "Anvil" },
  { id: `${L2}/slip44:60`, symbol: "ETH", decimals: 18, network: "Base" },
];
test("the network name comes from the project view, with the built-in names as fallback", () => {
  assert.equal(assetInfo(`${L2}/slip44:60`, assets).network, "Base");
  assert.equal(assetInfo("eip155:999999/slip44:60").network, "EVM chain 999999");
});
test("one token on several networks is one offer unless its amounts differ", () => {
  const same = [
    { asset: `${L1}/erc20:0xa`, amount: "9000000" },
    { asset: `${L2}/erc20:0xb`, amount: "9000000" },
    { asset: `${L2}/slip44:60`, amount: "3000000000000000" },
  ];
  assert.equal(paymentGroups(same, assets).length, 2);
  assert.deepEqual(
    paymentOffers(same, assets).map(({ symbol, amount, networks }) => [symbol, amount, networks]),
    [
      ["USDC", "9", ["Anvil", "Base"]],
      ["ETH", "0.003", ["Base"]],
    ],
  );
  const differ = [
    { asset: `${L1}/erc20:0xa`, amount: "9000000" },
    { asset: `${L2}/erc20:0xb`, amount: "9500000" },
  ];
  assert.deepEqual(
    paymentOffers(differ, assets).map(({ amount, networks }) => [amount, networks]),
    [
      ["9", ["Anvil"]],
      ["9.5", ["Base"]],
    ],
  );
});
test("both page contracts contain every literal JS element reference exactly once", async () => {
  for (const page of ["create", "storefront"]) {
    const html = await readFile(
      new URL(`../web/${page}/index.html`, import.meta.url),
      "utf8",
    );
    const scripts = (await readdir(new URL(`../web/${page}/`, import.meta.url))).filter((name) => name.endsWith(".js"));
    const js = (
      await Promise.all(scripts.map((name) => readFile(new URL(`../web/${page}/${name}`, import.meta.url), "utf8")))
    ).join("\n");
    const ids = [...html.matchAll(/\bid="([^"]+)"/g)].map((value) => value[1]);
    assert.equal(new Set(ids).size, ids.length, `${page}: duplicate HTML IDs`);
    for (const match of html.matchAll(/\bpattern="([^"]+)"/g))
      assert.doesNotThrow(
        () => new RegExp(`^(?:${match[1]})$`, "v"),
        `${page}: invalid pattern attribute`,
      );
    for (const match of js.matchAll(/\bel\("([^"]+)"\)/g))
      assert.ok(ids.includes(match[1]), `${page}: missing #${match[1]}`);
    assert.doesNotMatch(
      js,
      /\.innerHTML\s*=/,
      `${page}: unsafe merchant-content rendering`,
    );
    assert.ok(html.includes('aria-live="polite"'));
  }
  // Each file a page asks for is one the server has.
  const served = await readFile(new URL("../src/http/assets.rs", import.meta.url), "utf8");
  const page = await readFile(new URL("../web/storefront/index.html", import.meta.url), "utf8");
  const own = ["app.js", "store.css", "store-theme.js"];
  for (const [, name] of page.matchAll(/(?:href|src)="\/([a-z-]+\.[a-z]+)"/g))
    assert.ok(own.includes(name) || served.includes(`"${name}"`), `${name} is not served`);
  const merchant = await readFile(
    new URL("../web/create/app.js", import.meta.url),
    "utf8",
  );
  // The merchant's page keeps nothing: there is no session, key or token to keep.
  assert.doesNotMatch(merchant, /(?:localStorage|sessionStorage|document\.cookie)/);
});

test("the picker preselects the first token on its cheapest network", () => {
  const options = [
    { asset: `${L1}/erc20:0xa`, amount: "9500000" },
    { asset: `${L2}/erc20:0xb`, amount: "9000000" },
    { asset: `${L2}/slip44:60`, amount: "3000000000000000" },
  ];
  const groups = paymentGroups(options, assets);
  assert.equal(defaultAsset(groups), `${L2}/erc20:0xb`);
  assert.equal(cheapest(groups[0].options).amount, "9");
  assert.equal(defaultAsset([]), "");
});
test("colour keys are stable and orders map to a status tone", () => {
  assert.equal(networkTone(`${L2}/slip44:60`), "base");
  assert.equal(networkTone("eip155:12/slip44:60"), "n0");
  assert.equal(networkTone("eip155:13/slip44:60"), networkTone("eip155:13/erc20:0x1"));
  assert.equal(tokenTone("usdc"), "usdc");
  assert.equal(tokenTone("XYZ"), tokenTone("XYZ"));
  assert.equal(orderTone("delivered"), "success");
  assert.equal(orderTone("partial"), "pending");
  assert.equal(orderTone("late_payment"), "warning");
  assert.equal(orderTone("failed"), "danger");
  assert.equal(orderTone("awaiting_payment", true), "danger");
});
test("after the window a seen payment waits for confirmation and the rest is over", () => {
  const now = Date.parse("2026-12-26T12:00:00Z");
  const open = { status: "seen", expires_at: "2026-12-26T12:00:01Z" };
  const over = { ...open, expires_at: "2026-12-26T12:00:00Z" };
  assert.equal(orderState(open, now).title, "Payment detected");
  assert.equal(orderState(over, now).title, "Waiting for confirmation");
  assert.match(orderState(over, now).help, /Don't send it again\.$/);
  assert.equal(orderState(over, now).paying, false);
  for (const status of ["awaiting_payment", "partial"]) {
    assert.equal(orderState({ ...open, status }, now).paying, true);
    const lapsed = orderState({ ...over, status }, now);
    assert.deepEqual([lapsed.title, lapsed.tone, lapsed.paying], ["Expired", "danger", false]);
  }
  const review = orderState({ ...over, status: "manual_review" }, now);
  assert.deepEqual([review.title, review.tone, review.problem], ["Under review", "warning", true]);
  assert.match(review.help, /late or still unconfirmed.*Don't pay again\.$/);
  const late = orderState({ ...over, status: "late_payment" }, now);
  assert.equal(late.title, "Paid, but sold out");
  assert.match(late.help, /Contact the merchant for a refund/);
  assert.equal(orderState({ ...over, status: "unheard" }, now).title, "Checking");
});
test("the payment window counts down as m:ss and never goes negative", () => {
  assert.equal(countdown(0), "0:00");
  assert.equal(countdown(-5), "0:00");
  assert.equal(countdown(65), "1:05");
  assert.equal(countdown(3599), "59:59");
  assert.equal(countdown(3725), "1:02:05");
  assert.equal(countdown("x"), "0:00");
});
test("received progress is an exact share clamped to 0 to 100", () => {
  assert.equal(progressPercent("0", "1000"), 0);
  assert.equal(progressPercent("250", "1000"), 25);
  assert.equal(progressPercent("1", "3"), 33.3);
  assert.equal(progressPercent("2000", "1000"), 100);
  assert.equal(progressPercent("1", "0"), 0);
  assert.equal(progressPercent("bad", "10"), 0);
});
test("a merchant's light or dark wins, else the visitor's choice, else the system's", () => {
  assert.deepEqual(resolveTheme({ lock: "dark", saved: "light", system: false }), {
    mode: "dark",
    locked: true,
    chosen: true,
  });
  assert.equal(resolveTheme({ saved: "dark", system: false }).mode, "dark");
  assert.equal(resolveTheme({ saved: "dark" }).locked, false);
  assert.equal(resolveTheme({ system: true }).mode, "dark");
  assert.equal(resolveTheme({ system: false }).chosen, false);
  assert.equal(resolveTheme({ lock: "sepia", saved: "x" }).mode, "light");
  assert.equal(resolveTheme().mode, "light");
});

test("access fragments carry only well-formed keys", () => {
  const key = "key_0123456789abcdef";
  assert.equal(parseAccessFragment(`#access=${key}`), key);
  assert.equal(parseAccessFragment("#access=short"), null);
  assert.equal(parseAccessFragment(`#access=${"a".repeat(129)}`), null);
  assert.equal(parseAccessFragment(`#access=${key}&x=1`), null);
  assert.equal(parseAccessFragment("#order/ord_1"), null);
  assert.equal(parseAccessFragment(""), null);
  assert.equal(parseAccessFragment(undefined), null);
});
test("access periods are parsed and totalled", () => {
  assert.deepEqual(parsePeriod("2 weeks"), { count: 2, unit: "week" });
  assert.equal(parsePeriod("lifetime"), null);
  assert.equal(parsePeriod(null), null);
  assert.equal(isPeriodic("1 month"), true);
  assert.equal(isPeriodic("lifetime"), false);
  assert.equal(formatDuration("1 month", 3), "3 months");
  assert.equal(formatDuration("2 weeks", 2), "4 weeks");
  assert.equal(formatDuration("1 year", 1), "1 year");
  assert.equal(formatDuration("12 hours", 2), "24 hours");
  assert.equal(formatDuration("lifetime", 2), "");
  assert.equal(accessLabel("lifetime"), "Lifetime access");
  assert.equal(accessLabel("1 month"), "Access for 1 month");
  assert.equal(accessLabel(null), "");
});
test("access decides buyability and the quantity limit", () => {
  assert.deepEqual(accessLimit({ access: null, available: 5 }, 2), {
    periodic: false, buyable: true, renewal: false, max: 3,
  });
  assert.equal(accessLimit({ access: "lifetime", available: 0 }).buyable, false);
  assert.equal(accessLimit({ access: null, available: 500 }).max, 100);
  // No Stock or Seats: no limit but the bag's own.
  assert.deepEqual(accessLimit({ access: null, available: null }, 1), {
    periodic: false, buyable: true, renewal: false, max: 99,
  });
  const slot = { access: "1 month", available: 0, renewal: false };
  assert.equal(accessLimit(slot).buyable, false);
  assert.equal(accessLimit(slot).max, 0);
  const renew = accessLimit({ ...slot, renewal: true }, 10);
  assert.deepEqual(renew, { periodic: true, buyable: true, renewal: true, max: 90 });
  const free = accessLimit({ access: "30 days", available: 1, renewal: false }, 0);
  assert.equal(free.max, 100);
  assert.equal(free.renewal, false);
  assert.equal(keyTail("key_0123456789abcdef"), "abcdef");
});
test("an order left for review says what arrived, exactly, and that the seller decides", () => {
  const order = {
    asset: "eip155:1/erc20:0xusdc",
    amount: "2500000",
    asset_display: { id: "eip155:1/erc20:0xusdc", symbol: "USDC", decimals: 6, network: "Ethereum" },
    stray: [
      { chain: "eip155:8453", asset: "eip155:8453/erc20:0xusdc", amount: "2500000", confirmed: true,
        asset_display: { id: "eip155:8453/erc20:0xusdc", symbol: "USDC", decimals: 6, network: "Base" } },
      { chain: "eip155:1", asset: "eip155:1/slip44:60", amount: "1500000000000000000", confirmed: true, asset_display: null },
      { chain: "eip155:1", asset: "eip155:1/slip44:1", amount: "9", confirmed: false, asset_display: null },
    ],
  };
  assert.equal(
    strayNotice(order),
    "2.5 USDC on Base and 1.5 ETH on Ethereum arrived, not the 2.5 USDC on Ethereum this order asked for. The seller will sort it out with you. Don't pay again.",
  );
  // A token the server doesn't describe is shown as exact units, never guessed.
  assert.match(
    strayNotice({ ...order, stray: [{ chain: "eip155:1", asset: "eip155:1/erc20:0xabcdef0123456789", amount: "7", confirmed: true, asset_display: null }] }),
    /^7 units of 0xabcd…6789 on Ethereum arrived/,
  );
  // An order that can still be paid is not told to stop: it still needs its own payment.
  assert.match(
    strayNotice({ ...order, status: "awaiting_payment" }),
    /The seller will sort it out with you\. This order still needs its own payment\.$/,
  );
  assert.match(strayNotice({ ...order, status: "manual_review" }), /Don't pay again\.$/);
  // Nothing confirmed, nothing to say.
  assert.equal(strayNotice({ ...order, stray: [order.stray[2]] }), null);
  assert.equal(strayNotice({ ...order, stray: [] }), null);
  assert.equal(strayNotice({ asset: "x", amount: "1" }), null);
});
