// What the shop's layouts and maps work out before anything is drawn.
import test from "node:test";
import assert from "node:assert/strict";
import { commonOptions, describe, neighbour, pickable, shortName, totalOf } from "../web/map.js";
import {
  byDate,
  countable,
  dateParts,
  moneyLabel,
  openLabel,
  productOf,
  progressOf,
  stockLabel,
  tagline,
  tagsOf,
} from "../web/products.js";
import { accessLimit } from "../web/ui.js";

import { readFileSync } from "node:fs";
import { byDay, clockOf, hourLabel, lengthLabel, timeLabel } from "../web/booking.js";
import { chaptersOf, neighbours } from "../web/collections.js";
import { holdsLabel, itemAt, sectionAt, sectionOf, sectionPath } from "../web/sections.js";

const map = {
  tiers: [
    { name: "Front", price: "$35", payment_options: [{ asset: "usdc", amount: "35" }, { asset: "eth", amount: "3" }] },
    { name: "Back", price: "$20", payment_options: [{ asset: "usdc", amount: "20" }] },
  ],
  places: [
    { sku: "s~A1", name: "A1", tier: "Front", available: 1 },
    { sku: "s~A2", name: "A2", tier: "Front", available: 0, free_at: "2027-01-02T00:00:00Z" },
    { sku: "s~B1", name: "B1", tier: "Back", available: 1, note: "Aisle" },
  ],
};

test("picked places cost their exact sum, in a token all of them take", () => {
  assert.equal(totalOf(map, new Set(["s~A1", "s~B1"]), "usdc"), "55");
  assert.equal(totalOf(map, new Set(["s~A1", "s~B1"]), "eth"), null);
  const assets = (...skus) => commonOptions(map, new Set(skus)).map((option) => option.asset);
  assert.deepEqual(assets("s~A1"), ["usdc", "eth"]);
  assert.deepEqual(assets("s~A1", "s~B1"), ["usdc"]);
  assert.deepEqual(assets(), ["usdc", "eth"]);
});

test("a place says in words what its square can't", () => {
  const [a1, a2, b1] = map.places;
  assert.equal(describe(a1, map.tiers[0]), "A1, Front, $35, free");
  assert.equal(describe(a2, map.tiers[0]), "A2, Front, $35, taken until 2027-01-02");
  assert.equal(describe(b1, map.tiers[1]), "B1, Back, $20, Aisle, free");
  assert.equal(pickable(a2), false);
  assert.equal(pickable({ ...a2, renewal: true }), true);
  assert.deepEqual(["A12", "Box 3", "Sofa", "12 A", "101, row 5, seat 7"].map(shortName), ["12", "3", "Sof", "A", "7"]);
});

test("arrows walk to the nearest place that way, over gaps and labels", () => {
  const cells = [{ r: 0, c: 0 }, { r: 0, c: 3 }, { r: 1, c: 0 }, { r: 5, c: 3 }];
  assert.equal(neighbour(cells, cells[0], "ArrowRight"), cells[1]);
  assert.equal(neighbour(cells, cells[0], "ArrowDown"), cells[2]);
  assert.equal(neighbour(cells, cells[1], "ArrowDown"), cells[3]);
  assert.equal(neighbour(cells, cells[0], "ArrowUp"), null);
  assert.equal(neighbour(cells, cells[0], "Enter"), null);
});

test("a date is the clock's there, whoever looks", () => {
  const parts = dateParts("2026-12-31T19:30", "en-US");
  assert.deepEqual([parts.month, parts.day, parts.weekday, parts.time], ["Dec", "31", "Thu", "19:30"]);
  assert.equal(dateParts("2026-12-31T00:00", "en-US").time, "");
  assert.equal(dateParts(null), null);
  const sorted = byDate([{ sku: "b", date: "2027-02-01T00:00" }, { sku: "x" }, { sku: "a", date: "2027-01-01T00:00" }]);
  assert.deepEqual(sorted.map((product) => product.sku), ["a", "b", "x"]);
});

test("a list says the first sentence of a description, plainly", () => {
  assert.equal(tagline("## Fast\n- one\n\n**Notes** for [you](/shop/a), `now`."), "Notes for you, now.");
  assert.equal(tagline(""), "");
  assert.equal(tagline("x".repeat(20), 10), `${"x".repeat(9)}…`);
});

test("options and places are found by their product", () => {
  const products = [
    { sku: "show", kind: "ticket", choice: "map", choices: 40, available: 12, open_choices: 12 },
    { sku: "app", kind: "software", choice: "options", options: [{}, {}] },
    { sku: "app-2", kind: "software", choice: "" },
  ];
  assert.equal(productOf(products, "show~A5"), products[0]);
  assert.equal(productOf(products, "app-2"), products[2]);
  assert.equal(productOf(products, "gone~A5"), undefined);
  assert.deepEqual(stockLabel(products[0]), ["12 of 40 free", "in"]);
  assert.deepEqual(products.map(openLabel), ["Choose places", "See the plans", "Buy"]);
  // There is one of a seat; how long an ad is held can be chosen.
  assert.equal(countable({ kind: "ticket", place: true }), false);
  assert.equal(countable({ kind: "slot", place: true, access: "1 month" }), true);
});

const store = {
  home: "shop",
  sections: [
    { slug: "shop", view: "grid", products: ["mug", "pro"], posts: 0 },
    { slug: "blog", view: "feed", products: ["pro", "tip"], posts: 3 },
    { slug: "support", view: "support", products: ["tip"], posts: 0 },
  ],
};
test("each section has an address, and the front page the store's own", () => {
  assert.equal(sectionPath(store, "shop"), "/");
  assert.equal(sectionPath(store, "blog"), "/blog");
  assert.equal(sectionAt(store, "/").slug, "shop");
  assert.equal(sectionAt(store, "/shop").slug, "shop");
  assert.equal(sectionAt(store, "/blog/").slug, "blog");
  for (const nowhere of ["/gone", "/shop/mug", "/Blog"]) assert.equal(sectionAt(store, nowhere), null);
  assert.deepEqual(itemAt("/blog/Hello_1.0"), { section: "blog", slug: "Hello_1.0" });
  for (const other of ["/", "/blog", "/blog/", "/Blog/a", "/blog/a/b", "/blog/a%20b"]) assert.equal(itemAt(other), null);
  assert.equal(sectionAt({ home: null, sections: [] }, "/"), null);
});

test("a product leads back to the section it was reached from", () => {
  assert.equal(sectionOf(store, { sku: "pro" }, "blog").slug, "blog");
  assert.equal(sectionOf(store, { sku: "pro" }, "").slug, "shop");
  assert.equal(sectionOf(store, { sku: "mug" }, "blog").slug, "shop");
  assert.equal(sectionOf(store, { sku: "tip" }).slug, "support");
  assert.equal(sectionOf(store, { section: "blog" }).slug, "blog");
  assert.equal(sectionOf(store, { sku: "gone" }), null);
  assert.equal(holdsLabel(store.sections[1]), "2 products · 3 posts");
});

test("every icon and view a sheet offers is drawn here, and no reserved word is a page", () => {
  const rust = readFileSync(new URL("../src/commerce/sections.rs", import.meta.url), "utf8");
  const ui = readFileSync(new URL("../web/ui.js", import.meta.url), "utf8");
  const words = (name) => [...new RegExp(`${name}: \\[&str; \\d+\\] = \\[([^\\]]+)\\]`).exec(rust)[1].matchAll(/"(\w+)"/g)].map((m) => m[1]);
  const markdown = readFileSync(new URL("../web/markdown.js", import.meta.url), "utf8");
  for (const word of words("RESERVED")) assert.match(markdown, new RegExp(`\\b${word}\\b`), word);
  for (const icon of words("ICONS")) assert.match(ui, new RegExp(`^  ${icon}: "M`, "mi"), icon);
  const layouts = readFileSync(new URL("../web/layouts.js", import.meta.url), "utf8");
  const posts = ["feed", "library", "media", "course"];
  for (const view of words("NAMES").filter((name) => !posts.includes(name)))
    assert.match(layouts, new RegExp(`^  ${view}: \\{ className`, "m"), view);
});

test("a time is read by the clock there", () => {
  assert.deepEqual(clockOf("2027-01-15 14:30"), { day: "2027-01-15", minute: 870 });
  assert.equal(clockOf("A5"), null);
  assert.equal(hourLabel(24 * 60), "00:00");
  assert.equal(timeLabel("2027-01-15 23:00", 120, "en-US"), "Fri, Jan 15 · 23:00–01:00");
  assert.equal(timeLabel("A5", 60), "A5");
  assert.deepEqual([60, 45, 90, 120].map(lengthLabel), ["1 hour", "45 min", "1 hour 30 min", "2 hours"]);
  const days = byDay([{ name: "2027-01-15 14:00" }, { name: "2027-01-16 09:00" }, { name: "2027-01-15 15:00" }]);
  assert.deepEqual([...days].map(([day, list]) => [day, list.length]), [["2027-01-15", 2], ["2027-01-16", 1]]);
});

test("a campaign says how far it is, and never too soon that it is there", () => {
  const now = Date.parse("2027-01-01T00:00:00Z");
  const of = (raised, extra = {}) =>
    progressOf({ campaign: { goal: "6500", unit: "USD", raised, backers: 1 }, on_sale: true, ...extra }, now);
  assert.equal(of(6499.99).percent, 99);
  assert.equal(of(13_000).percent, 200);
  assert.equal(of(10).backers, "1 backer");
  assert.equal(of(0, { on_sale_until: "2027-01-02T12:00:00Z" }).left, "2 days left");
  assert.equal(of(0, { on_sale_until: "2026-12-31T00:00:00Z", on_sale: false }).left, "Ended");
  assert.equal(progressOf({}), null);
  assert.equal(moneyLabel(1234.5, "USD", "en-US"), "$1,234.50");
  assert.equal(moneyLabel("6500", "usd", "en-US"), "$6,500");
  assert.equal(moneyLabel(0.25, "ETH", "en-US"), "0.25 ETH");
  assert.deepEqual(stockLabel({ kind: "campaign", on_sale: false }), ["Ended", "out"]);
});

test("a gift is as large as one likes, anything else is counted", () => {
  assert.equal(countable({ kind: "donation" }), true);
  assert.equal(accessLimit({ kind: "donation" }).max, 10_000);
  assert.equal(accessLimit({ kind: "goods" }).max, 100);
  assert.equal(accessLimit({ kind: "campaign", available: 3 }).max, 3);
});

test("times are free by number, tags by how common they are", () => {
  assert.deepEqual(stockLabel({ kind: "booking", choice: "hours", available: 9, open_choices: 8 }), ["8 times free", "in"]);
  assert.deepEqual(tagsOf([{ tags: ["Sea"] }, { tags: ["Night", "Sea"] }, {}]), ["Sea", "Night"]);
});

test("lessons keep their order and chapters", () => {
  const posts = [["a", "One"], ["b", "One"], ["c", ""], ["d", "Two"]].map(([id, chapter]) => ({ id, chapter }));
  assert.deepEqual(chaptersOf(posts).map((part) => [part.title, part.posts.length]), [["One", 2], ["", 1], ["Two", 1]]);
  const { before, after, number, total } = neighbours(posts, "b");
  assert.deepEqual([before.id, after.id, number, total], ["a", "c", 2, 4]);
  assert.equal(neighbours(posts, "gone"), null);
});
