import test from "node:test";
import assert from "node:assert/strict";
import { bowl, oval, placeIn, spanOf } from "../web/bowl.js";
import { blockLabel, planOf, seatsOf, together } from "../web/stands.js";
import { freeOf, seatCount } from "../web/map.js";
import { dayAfter, monthDays, nightsBetween, stayOf } from "../web/stays.js";
import { isNightly, isTimed, kindOf, stockLabel } from "../web/products.js";

test("each ring of a table goes round once, clockwise", () => {
  for (const [rows, columns] of [[10, 16], [8, 12], [5, 5]]) {
    const rings = new Map();
    for (let r = 0; r < rows; r++)
      for (let c = 0; c < columns; c++) {
        const { ring, at } = placeIn(rows, columns, r, c);
        rings.set(ring, [...(rings.get(ring) || []), at]);
      }
    for (const [ring, places] of rings) {
      const count = Math.max(1, 2 * (rows + columns - 4 * ring) - 4);
      if (Math.min(rows, columns) - 2 * ring < 2) continue;
      assert.deepEqual(places.sort((a, b) => a - b), Array.from({ length: count }, (_, i) => i), `${rows}×${columns} ring ${ring}`);
    }
  }
  assert.deepEqual(placeIn(10, 16, 0, 3), { ring: 0, at: 3 });
  assert.deepEqual(placeIn(10, 16, 2, 1), { ring: 1, at: 39 });
});
test("cells of a ring meet end to end, and one over a corner stays whole", () => {
  const [a, b] = [spanOf(10, 16, 0, [3]), spanOf(10, 16, 0, [4])];
  assert.ok(Math.abs(a[1] - b[0]) < 1e-12);
  // The middle of the top is where an oval begins.
  assert.equal(spanOf(10, 16, 0, [8])[0], 0);
  const corner = spanOf(10, 16, 0, [47, 0, 1]);
  assert.ok(Math.abs(corner[1] - corner[0] - 3 / 48) < 1e-12);
});
test("an oval is measured by its length, not by its angle", () => {
  const { at, length } = oval(100, 100);
  assert.ok(Math.abs(length - 2 * Math.PI * 100) < 0.1);
  const flat = oval(200, 100);
  const [x, y] = flat.at(0.25);
  assert.ok(Math.abs(x - 200) < 0.5 && Math.abs(y) < 1);
  assert.ok(Math.abs(at(0)[1] + 100) < 1e-6);
});
test("a stadium has a shape for each block and a field in the middle", () => {
  const cells = [{ r: 1, c: 1, h: 4, w: 6, text: "PITCH" }];
  for (let r = 0; r < 6; r++)
    for (let c = 0; c < 8; c++) if (!r || !c || r === 5 || c === 7) cells.push({ r, c, h: 1, w: 1, block: `${r}-${c}` });
  const { shapes, field, width, height } = bowl({ rows: 6, columns: 8, cells });
  assert.equal(shapes.length, 24);
  assert.equal(field.text, "PITCH");
  assert.ok(width > height && field.width < width && field.height < height);
  // Nothing is drawn outside, and no two blocks have one middle.
  for (const { path } of shapes)
    for (const [x, y] of path.slice(1, -1).split("L").map((pair) => pair.split(" ").map(Number)))
      assert.ok(Math.abs(x) <= width / 2 && Math.abs(y) <= height / 2, `${x} ${y}`);
  assert.equal(new Set(shapes.map(({ x, y }) => `${x.toFixed()} ${y.toFixed()}`)).size, 24);
});

const block = { code: "101", name: "101", note: "", tier: "Lower", access: null, rows: 3, groups: [2, 2], free: 11, seats: "cup~101." };
const tiers = [{ name: "Lower", price: "$45", payment_options: [] }];
test("the seats of a block are all there, and the known ones as they are", () => {
  const seats = seatsOf(block, [{ sku: "cup~101.1.2", available: 0 }]);
  assert.equal(seats.length, 12);
  assert.deepEqual([seats[1].sku, seats[1].available, seats[1].name], ["cup~101.1.2", 0, "101, row 1, seat 2"]);
  assert.deepEqual([seats[11].sku, seats[11].available], ["cup~101.3.4", 1]);
  // Numbered rows at both ends, and an aisle between the second seat and the third.
  const plan = planOf(block, { tiers }, seats);
  assert.equal(plan.columns, 7);
  const columns = plan.cells.filter((cell) => cell.sku && cell.r === 1).map((cell) => cell.c);
  assert.deepEqual(columns, [1, 2, 4, 5]);
  assert.equal(blockLabel({ tiers }, block), "101, Lower, $45, 11 free");
  assert.equal(seatCount(block, new Set(["cup~101.1.1", "cup~1011.1.1", "cup~102.1.1"])), 1);
  assert.deepEqual(freeOf({ places: seats, blocks: [block] }, tiers[0]), { free: 11, all: 12 });
});
test("the best seats are side by side, near the front and the middle, on one side of an aisle", () => {
  const wide = { ...block, groups: [6] };
  const names = (from, taken, count) => {
    const known = taken.map((at) => ({ sku: `cup~101.${at}`, available: 0 }));
    return together(from, seatsOf(from, known), count)?.map((seat) => `${seat.row}.${seat.seat}`);
  };
  assert.deepEqual(names(wide, [], 2), ["1.3", "1.4"]);
  assert.deepEqual(names(wide, ["1.2", "1.3", "1.4", "1.5"], 2), ["2.3", "2.4"]);
  assert.deepEqual(names(block, [], 2), ["1.1", "1.2"]);
  assert.equal(names(block, [], 3), undefined);
});

test("a stay is every night from the day of arrival to the day of leaving", () => {
  assert.equal(dayAfter("2026-12-31"), "2027-01-01");
  assert.equal(dayAfter("2028-02-28"), "2028-02-29");
  const free = new Set(["2026-12-30", "2026-12-31", "2027-01-01", "2027-01-03"]);
  assert.deepEqual(nightsBetween(free, "2026-12-30", "2027-01-02"), ["2026-12-30", "2026-12-31", "2027-01-01"]);
  // Over a taken night, backwards, or no night at all.
  assert.equal(nightsBetween(free, "2026-12-31", "2027-01-04"), null);
  assert.equal(nightsBetween(free, "2027-01-01", "2026-12-30"), null);
  assert.equal(nightsBetween(free, "2027-01-01", "2027-01-01"), null);
  assert.deepEqual(stayOf(["2026-12-31", "2026-12-30"]), { arrival: "2026-12-30", leaving: "2027-01-01", nights: 2 });
  assert.equal(stayOf([]), null);
});
test("a month is always as high, and begins on its own day of the week", () => {
  const days = monthDays("2027-02");
  assert.equal(days.length, 42);
  assert.deepEqual([days[0], days[27], days[28]], ["2027-02-01", "2027-02-28", ""]);
  assert.equal(monthDays("2027-01").indexOf("2027-01-01"), 4);
});
test("nights are times of their own kind, spoken of by the day", () => {
  const flat = { kind: "booking", choice: "nights", available: 3, open_choices: 3, on_sale: true };
  assert.ok(isTimed(flat) && isNightly(flat));
  assert.equal(kindOf(flat).choose, "Pick your dates");
  assert.deepEqual(stockLabel(flat), ["3 nights free", "in"]);
});
