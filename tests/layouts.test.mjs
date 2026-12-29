// What the shop's layouts and maps work out before anything is drawn.
import test from "node:test";
import assert from "node:assert/strict";
import { commonOptions, describe, neighbour, pickable, shortName, totalOf } from "../web/map.js";
import {
  byDate,
  byKind,
  countable,
  dateParts,
  openLabel,
  productOf,
  stockLabel,
  tagline,
} from "../web/products.js";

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
  assert.deepEqual(["A12", "Box 3", "Sofa"].map(shortName), ["12", "3", "Sof"]);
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
  assert.equal(tagline("## Fast\n- one\n\n**Notes** for [you](/p/a), `now`."), "Notes for you, now.");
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
  assert.deepEqual(byKind(products).map(([kind, list]) => [kind, list.length]), [["ticket", 1], ["software", 2]]);
  // There is one of a seat; how long an ad is held can be chosen.
  assert.equal(countable({ kind: "ticket", place: true }), false);
  assert.equal(countable({ kind: "slot", place: true, access: "1 month" }), true);
});
