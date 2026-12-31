// A map of places, as its seller drew it in a sheet: seats in a hall, ads on a page, hours
// of a week. Nothing here knows which. A cell is a place to pick, or a label.
import { icon, node, price, whenLabel } from "./ui.js";
import { priceTerm, whole } from "./products.js";
import { timeLabel } from "./booking.js";

// Past this many columns, places are seats: small squares with a short name.
const WIDE = 9;
// So are more places than this, however few the columns: a bus, a cabin.
const MANY = 40;
/** Colours the tiers are told apart by, in order. */
const TONES = 6;

/** What a small square says of a place: the last part of its name that tells it from its
 *  neighbours (`A12` -> `12`, `Box 3` -> `3`, `12 A` -> `A`). */
export const shortName = (name) =>
  /\s(\S{1,3})$/.exec(name)?.[1] || /(\d+)\D*$/.exec(name)?.[1] || String(name).slice(0, 3);
/** Whether a place can be picked: it is free, or the buyer's own to renew. */
export const pickable = (place) => place.renewal || place.available == null || place.available > 0;
/** What a place is, in words: "A5, VIP, 50 USDC, by the window, taken until 2026-12-31". */
export function describe(place, tier) {
  const state = place.renewal
    ? "yours, can be renewed"
    : pickable(place)
      ? "free"
      : `taken${place.free_at ? ` until ${whenLabel(place.free_at.slice(0, 10))}` : ""}`;
  return [place.name, tier?.name !== tier?.price && tier?.name, tier?.price, place.note, state]
    .filter(Boolean)
    .join(", ");
}
/** What the picked places cost together in `asset`, as an exact amount, or null when one of
 *  them can't be paid in it. */
export function totalOf(map, picked, asset) {
  let total = 0n;
  for (const place of map.places) {
    if (!picked.has(place.sku)) continue;
    const tier = map.tiers.find((value) => value.name === place.tier);
    const option = tier?.payment_options.find((value) => value.asset === asset);
    if (!option) return null;
    total += BigInt(option.amount);
  }
  return total.toString();
}
/** The payment options every picked place takes (with none picked, the first tier's). */
export function commonOptions(map, picked) {
  const names = new Set(map.places.filter((p) => picked.has(p.sku)).map((p) => p.tier));
  const tiers = map.tiers.filter((tier) => (names.size ? names.has(tier.name) : tier === map.tiers[0]));
  const [first, ...others] = tiers;
  return (first?.payment_options || []).filter((option) =>
    others.every((tier) => tier.payment_options.some((value) => value.asset === option.asset)),
  );
}
// The nearest place from `from` in the direction of an arrow key: straight ahead first.
export function neighbour(cells, from, key) {
  const [down, across] = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] }[key] || [];
  if (down === undefined) return null;
  let best = null;
  let least = Infinity;
  for (const cell of cells) {
    const ahead = (cell.r - from.r) * down + (cell.c - from.c) * across;
    const aside = Math.abs((cell.r - from.r) * across) + Math.abs((cell.c - from.c) * down);
    if (ahead <= 0) continue;
    const far = ahead + aside * 4;
    if (far < least) [best, least] = [cell, far];
  }
  return best;
}
/** The colour of the price a place or a block is sold at. */
export const toneOf = (map, place) => String(Math.max(0, map.tiers.findIndex((tier) => tier.name === place.tier)) % TONES);

/** How many of the picked places are seats of a block. */
export const seatCount = (block, picked) => [...picked].filter((sku) => sku.startsWith(block.seats)).length;
/** One stop for the Tab key in `frame`; the arrows walk from place to place. `buttons` holds
 *  the button of each cell. */
export function walk(frame, cells, buttons) {
  const reach = (cell) => {
    for (const button of buttons.values()) button.setAttribute("tabindex", "-1");
    const button = cell && buttons.get(cell);
    button?.setAttribute("tabindex", "0");
    return button;
  };
  reach(cells.find((cell) => !buttons.get(cell).hasAttribute("aria-disabled")) || cells[0]);
  frame.addEventListener("keydown", (event) => {
    const from = cells.find((cell) => buttons.get(cell) === event.target);
    const next = from && neighbour(cells, from, event.key);
    if (!next) return;
    event.preventDefault();
    reach(next)?.focus();
  });
}

/** The map as a grid of buttons and labels. `toggle(sku)` is called for a place picked or
 *  let go, `open(code)` for a block of seats. Returns the element and `update(picked)`, which
 *  shows what is picked. */
export function mapGrid(map, { toggle, open }) {
  const dense = map.seats || map.columns > WIDE || map.places.length > MANY;
  const grid = node("div", null, `map-grid ${dense ? "dense" : "roomy"}`);
  grid.setAttribute("role", "group");
  grid.setAttribute("aria-label", "Places");
  grid.style.setProperty("--columns", String(map.columns));
  const places = new Map(map.places.map((place) => [place.sku, place]));
  const blocks = new Map((map.blocks || []).map((block) => [block.code, block]));
  const buttons = new Map();
  for (const cell of map.cells) {
    const place = places.get(cell.sku);
    const block = blocks.get(cell.block);
    const element = cell.text ? labelNode(cell) : block ? blockNode(map, block, open) : place && placeNode(map, place, cell, dense, toggle);
    if (!element) continue;
    element.style.gridArea = `${cell.r + 1} / ${cell.c + 1} / span ${cell.h} / span ${cell.w}`;
    if (!cell.text) buttons.set(cell, element);
    grid.append(element);
  }
  walk(grid, [...buttons.keys()], buttons);
  return {
    element: grid,
    update: (chosen) => {
      for (const [cell, button] of buttons) {
        const block = blocks.get(cell.block);
        if (!block) button.setAttribute("aria-pressed", String(chosen.has(cell.sku)));
        else button.dataset.picked = seatCount(block, chosen) || "";
      }
    },
  };
}
function labelNode(cell) {
  const label = node("span", cell.text, "map-label");
  if (cell.h * cell.w > 1) label.classList.add("block");
  return label;
}
function placeNode(map, place, cell, dense, toggle) {
  const tier = map.tiers.find((value) => value.name === place.tier);
  const button = node("button", null, "map-place");
  button.type = "button";
  button.dataset.tier = toneOf(map, place);
  const words = describe(place, tier);
  button.setAttribute("aria-label", words);
  button.title = words;
  const free = pickable(place);
  if (!free) button.setAttribute("aria-disabled", "true");
  if (place.renewal) button.classList.add("own");
  if (dense && cell.h * cell.w === 1) button.append(node("span", shortName(place.name)));
  else {
    button.append(node("strong", place.name));
    if (place.note && cell.h * cell.w > 1) button.append(node("small", place.note, "map-note"));
    const cost = node("span", free ? tier?.price : place.free_at ? `Free from ${whenLabel(place.free_at.slice(0, 10))}` : "Taken", "map-price");
    if (free && priceTerm(place.access)) cost.append(node("small", ` ${priceTerm(place.access)}`));
    button.append(cost);
  }
  button.append(icon("check"));
  if (free) button.addEventListener("click", () => toggle(place.sku));
  return button;
}
// A block of seats: a coach, a stand. It opens.
function blockNode(map, block, open) {
  const tier = map.tiers.find((value) => value.name === block.tier);
  const button = node("button", null, "map-place map-block");
  button.type = "button";
  button.dataset.tier = toneOf(map, block);
  button.append(node("strong", block.name));
  if (block.note) button.append(node("small", block.note, "map-note"));
  button.append(node("span", tier?.price, "map-price"), node("small", block.free ? `${whole(block.free)} free` : "Sold out"));
  if (block.free) button.addEventListener("click", () => open(block.code));
  else button.setAttribute("aria-disabled", "true");
  return button;
}
/** A map small enough to show whole, in a frame of its own. */
export function placeMap(map, { picked, toggle }) {
  const { element, update } = mapGrid(map, { toggle });
  const frame = node("div", null, "map-frame");
  frame.append(element);
  update(picked);
  return { element: frame, update };
}
/** How many places of a price are free, seat by seat and in blocks, and of how many. */
export function freeOf(map, tier) {
  const places = map.places.filter((place) => !place.block && place.tier === tier.name);
  const blocks = map.blocks.filter((block) => block.tier === tier.name);
  const seats = (block) => block.rows * block.groups.reduce((sum, count) => sum + count, 0);
  return {
    free: blocks.reduce((sum, block) => sum + block.free, places.filter(pickable).length),
    all: blocks.reduce((sum, block) => sum + seats(block), places.length),
  };
}
/** What the colours of a map mean and cost. */
export function mapLegend(map) {
  const list = node("ul", null, "map-legend");
  let taken = false;
  for (const [index, tier] of map.tiers.entries()) {
    const { free, all } = freeOf(map, tier);
    taken ||= free < all;
    const row = node("li");
    const mark = node("span", null, "map-mark");
    mark.dataset.tier = String(index % TONES);
    const name = tier.name === tier.price ? tier.price : tier.name;
    row.append(mark, node("span", name));
    if (name !== tier.price) row.append(node("strong", tier.price));
    row.append(node("small", `${whole(free)} free`, "muted"));
    list.append(row);
  }
  if (taken) {
    const row = node("li");
    row.append(node("span", null, "map-mark taken"), node("span", "Taken", "muted"));
    list.append(row);
  }
  return list;
}
/** What is picked in one row, with what it costs together and a way to let go of it. */
export function pickedRow(label, note, cost, drop) {
  const row = node("li");
  const button = node("button", null, "icon-button bare");
  button.type = "button";
  button.append(icon("close"));
  button.setAttribute("aria-label", `Let go of ${label}`);
  button.addEventListener("click", drop);
  const name = node("span", label);
  if (note) name.append(node("small", note, "muted"));
  row.append(name, node("strong", cost), button);
  return row;
}
/** The picked places, each with its price and a way to let it go. */
export function pickedList(map, picked, { asset, assets, toggle }) {
  const list = node("ul", null, "map-picked");
  for (const place of map.places.filter((value) => picked.has(value.sku))) {
    const tier = map.tiers.find((value) => value.name === place.tier);
    const option = tier.payment_options.find((value) => value.asset === asset);
    const label = map.minutes ? timeLabel(place.name, map.minutes) : place.name;
    list.append(
      pickedRow(label, tier.name !== tier.price && tier.name, option ? price(option, assets) : tier.price, () => toggle(place.sku)),
    );
  }
  return list;
}
