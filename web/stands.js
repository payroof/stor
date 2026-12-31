// A hall too large to show seat by seat: its blocks first, as a plan or as the bowl of a
// stadium, then the seats of the one picked. Both stand in one frame, so nothing around it
// moves. Seats stay picked while others are looked at.
import { bowl } from "./bowl.js";
import { describe, mapGrid, pickable, seatCount, toneOf, walk } from "./map.js";
import { whole } from "./products.js";
import { action, emptyState, icon, node } from "./ui.js";
import { mapSkeleton } from "./skeleton.js";

const SVG = "http://www.w3.org/2000/svg";
// The most seats offered side by side.
const TOGETHER = 4;
const BEST = "Best together";

/** The seats of a block, front row first: `known` are those the server had something to say
 *  of, and every other one is free. */
export function seatsOf(block, known = []) {
  const said = new Map(known.map((seat) => [seat.sku, seat]));
  const seats = [];
  for (let row = 1; row <= block.rows; row++) {
    for (let seat = 1; seat <= block.groups.reduce((sum, n) => sum + n, 0); seat++) {
      const sku = `${block.seats}${row}.${seat}`;
      seats.push({
        sku,
        name: `${block.name}, row ${row}, seat ${seat}`,
        note: block.note,
        tier: block.tier,
        access: block.access,
        available: 1,
        ...said.get(sku),
        block: block.code,
        row,
        seat,
      });
    }
  }
  return seats;
}
/** A block as a map of its own: its rows, with a gap for each aisle and the number of the row
 *  at both ends. */
export function planOf(block, map, seats) {
  const gaps = [];
  block.groups.forEach((count, at) => {
    for (let i = 0; i < count; i++) gaps.push(at);
  });
  const columns = gaps.length + block.groups.length + 1;
  const cells = seats.map((seat) => ({ r: seat.row, c: seat.seat + gaps[seat.seat - 1], h: 1, w: 1, sku: seat.sku }));
  const label = (r, c, w, text) => ({ r, c, h: 1, w, text });
  for (let row = 1; row <= block.rows; row++)
    cells.push(label(row, 0, 1, String(row)), label(row, columns - 1, 1, String(row)));
  cells.push(label(0, 1, columns - 2, "FRONT"));
  return { columns, rows: block.rows + 1, cells, places: seats, blocks: [], tiers: map.tiers, seats: true };
}
/** The best `count` free seats side by side: near the front and near the middle, a row back
 *  being as good as two seats aside, and never across an aisle. Null when there are none. */
export function together(block, seats, count) {
  const wide = seats.length / block.rows;
  const aisles = new Set();
  block.groups.reduce((sum, n) => (aisles.add(sum + n), sum + n), 0);
  let best = null;
  let least = Infinity;
  for (let row = 0; row < block.rows; row++) {
    const line = seats.slice(row * wide, (row + 1) * wide);
    for (let from = 0; from + count <= wide; from++) {
      const run = line.slice(from, from + count);
      if (!run.every(pickable) || run.slice(0, -1).some((seat) => aisles.has(seat.seat))) continue;
      const far = row + Math.abs(from + count / 2 - wide / 2) / 2;
      if (far < least) [best, least] = [run, far];
    }
  }
  return best;
}
const tierOf = (map, block) => map.tiers.find((tier) => tier.name === block.tier);
/** What a block is, in words: "Block 101, Lower, $45, 212 free". */
export function blockLabel(map, block) {
  const tier = tierOf(map, block);
  return [block.name, tier?.name !== tier?.price && tier?.name, tier?.price, block.note, block.free ? `${whole(block.free)} free` : "sold out"]
    .filter(Boolean)
    .join(", ");
}

const shape = (tag, attributes = {}, className = "") => {
  const value = document.createElementNS(SVG, tag);
  for (const [name, given] of Object.entries(attributes)) value.setAttribute(name, String(given));
  if (className) value.setAttribute("class", className);
  return value;
};
// The bowl: every block of it a button, walked with the arrows like any map.
function bowlNode(map, { open, toggle }) {
  const { width, height, shapes, field } = bowl(map);
  const edge = 6;
  const svg = shape("svg", { viewBox: `${-width / 2 - edge} ${-height / 2 - edge} ${width + 2 * edge} ${height + 2 * edge}`, role: "group", "aria-label": "Blocks" }, "bowl");
  if (field) {
    const [w, h] = [field.width, field.height];
    const ground = shape("g", { "aria-hidden": "true" }, "bowl-field");
    ground.append(
      shape("rect", { x: -w / 2, y: -h / 2, width: w, height: h, rx: h / 14 }),
      shape("path", { d: `M0 ${-h / 2}V${h / 2}` }),
      shape("circle", { r: h / 6 }),
    );
    const text = shape("text", { y: -h / 3.4 });
    text.textContent = field.text;
    ground.append(text);
    svg.append(ground);
  }
  const buttons = new Map();
  const blocks = new Map(map.blocks.map((block) => [block.code, block]));
  const places = new Map(map.places.map((place) => [place.sku, place]));
  for (const { cell, path, x, y } of shapes) {
    const block = blocks.get(cell.block);
    const place = places.get(cell.sku);
    if (!block && !place) continue;
    const free = block ? block.free > 0 : pickable(place);
    const words = block ? blockLabel(map, block) : describe(place, tierOf(map, place));
    const button = shape("g", { role: "button", "aria-label": words, "data-tier": toneOf(map, block || place) }, "bowl-block");
    if (!free) button.setAttribute("aria-disabled", "true");
    const title = shape("title");
    title.textContent = words;
    const name = shape("text", { x: x.toFixed(1), y: y.toFixed(1) });
    name.textContent = (block || place).name;
    button.append(title, shape("path", { d: path }), name);
    const act = () => free && (block ? open(block.code) : toggle(place.sku));
    button.addEventListener("click", act);
    button.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" && event.key !== " ") return;
      event.preventDefault();
      act();
    });
    buttons.set(cell, button);
    svg.append(button);
  }
  walk(svg, [...buttons.keys()], buttons);
  const update = (picked) => {
    for (const [cell, button] of buttons) {
      const block = blocks.get(cell.block);
      const some = block ? seatCount(block, picked) > 0 : picked.has(cell.sku);
      button.classList.toggle("has-picked", some);
      if (!block) button.setAttribute("aria-pressed", String(some));
    }
  };
  return { element: svg, update };
}

/** The whole of it. `load(code)` reads the seats of a block into `map.places`, `toggle(sku)` is
 *  called for a place picked or let go, `swap(out, in)` for several at once, and
 *  `choose(code)` when another block is looked at (`""`: all of them). */
export function standsMap(map, { picked, toggle, swap, load, block = "", choose = () => {} }) {
  let chosen = picked;
  let drawn = null;
  let current = "";
  const frame = node("div", null, "stands");
  const head = node("div", null, "stands-head");
  const back = action("", () => show("", true), "icon-button");
  back.append(icon("back"));
  back.setAttribute("aria-label", "All blocks");
  back.title = "All blocks";
  // A list says what the drawing does, and finds a block by its name.
  const select = node("select", null, "stands-select");
  select.setAttribute("aria-label", "Block");
  const option = (value, text, disabled = false) => {
    const row = node("option", text);
    row.value = value;
    row.disabled = disabled;
    return row;
  };
  select.append(option("", "All blocks"), ...map.blocks.map((value) => option(value.code, blockLabel(map, value), !value.free)));
  select.addEventListener("change", () => show(select.value));
  const best = node("div", null, "stands-best");
  best.setAttribute("role", "group");
  best.setAttribute("aria-label", "Best seats together");
  for (let count = 1; count <= TOGETHER; count++) {
    const button = action(String(count), () => pickBest(count), "stands-count");
    button.setAttribute("aria-label", count === 1 ? "The best seat" : `The best ${count} seats side by side`);
    best.append(button);
  }
  const said = node("p", null, "stands-said muted");
  said.setAttribute("role", "status");
  head.append(select, back, said, best);
  const body = node("div", null, "map-frame stands-body");
  frame.append(head, body);

  const seatsHere = () => map.places.filter((place) => place.block === current);
  function pickBest(count) {
    const here = map.blocks.find((value) => value.code === current);
    const mine = seatsHere().filter((seat) => chosen.has(seat.sku));
    const found = together(here, seatsHere(), count);
    said.textContent = found ? BEST : `No ${count} side by side`;
    if (found) swap(mine.map((seat) => seat.sku), found.map((seat) => seat.sku));
  }
  // Once it is on the page: only there it has a width.
  const centre = () => requestAnimationFrame(() => body.scrollTo((body.scrollWidth - body.clientWidth) / 2, 0));
  function draw({ element, update }) {
    drawn = update;
    body.replaceChildren(element);
    update(chosen);
  }
  async function show(code, focus = false) {
    const left = current;
    current = map.blocks.some((value) => value.code === code) ? code : "";
    choose(current);
    select.value = current;
    said.textContent = current ? BEST : "Pick a block, then your seats";
    back.classList.toggle("away", !current);
    best.classList.toggle("away", !current);
    if (!current) {
      draw(map.oval ? bowlNode(map, { open: show, toggle }) : mapGrid(map, { open: show, toggle }));
      const from = map.blocks.find((value) => value.code === left);
      if (focus && from) body.querySelector(`[aria-label="${CSS.escape(blockLabel(map, from))}"]`)?.focus();
      // Wider than the window, it is looked at from the middle.
      centre();
      return;
    }
    drawn = null;
    body.replaceChildren(mapSkeleton());
    try {
      await load(code);
    } catch (error) {
      if (current === code) body.replaceChildren(emptyState("alert", error.message || "Unavailable", action("Try again", () => show(code))));
      return;
    }
    if (current !== code) return;
    draw(mapGrid(planOf(map.blocks.find((value) => value.code === code), map, seatsHere()), { toggle }));
    centre();
  }
  show(block);
  return {
    element: frame,
    update: (next) => {
      chosen = next;
      drawn?.(next);
    },
  };
}
