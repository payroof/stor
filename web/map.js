// A map of places, as its seller drew it in a sheet: seats in a hall, ads on a page, hours
// of a week. Nothing here knows which. A cell is a place to pick, or a label.
import { icon, node, price, whenLabel } from "./ui.js";
import { priceTerm } from "./products.js";
import { timeLabel } from "./booking.js";

// Past this many columns, places are seats: small squares with a short name.
const WIDE = 9;
/** Colours the tiers are told apart by, in order. */
const TONES = 6;

/** What a small square says of a place: the last part of its name that tells it from its
 *  neighbours (`A12` -> `12`, `Box 3` -> `3`). */
export const shortName = (name) => /(\d+)\D*$/.exec(name)?.[1] || String(name).slice(0, 3);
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
const toneOf = (map, place) => String(Math.max(0, map.tiers.findIndex((tier) => tier.name === place.tier)) % TONES);

/** The map as a grid of buttons and labels. `toggle(sku)` is called for a place picked or
 *  let go. Returns the element and `update(picked)`, which shows what is picked. */
export function placeMap(map, { picked, toggle }) {
  const dense = map.columns > WIDE;
  const grid = node("div", null, `map-grid ${dense ? "dense" : "roomy"}`);
  grid.setAttribute("role", "group");
  grid.setAttribute("aria-label", "Places");
  grid.style.setProperty("--columns", String(map.columns));
  const places = new Map(map.places.map((place) => [place.sku, place]));
  const cells = map.cells.filter((cell) => places.has(cell.sku));
  const buttons = new Map();
  const stand = (element, cell) => {
    element.style.gridArea = `${cell.r + 1} / ${cell.c + 1} / span ${cell.h} / span ${cell.w}`;
    return element;
  };
  for (const cell of map.cells) {
    if (cell.text) {
      const label = stand(node("span", cell.text, "map-label"), cell);
      if (cell.h * cell.w > 1) label.classList.add("block");
      grid.append(label);
      continue;
    }
    const place = places.get(cell.sku);
    if (!place) continue;
    const tier = map.tiers.find((value) => value.name === place.tier);
    const button = stand(node("button", null, "map-place"), cell);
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
    buttons.set(place.sku, button);
    grid.append(button);
  }
  // One stop for the Tab key; the arrows walk from place to place.
  const reach = (cell) => {
    for (const button of buttons.values()) button.tabIndex = -1;
    const button = cell && buttons.get(cell.sku);
    if (button) button.tabIndex = 0;
    return button;
  };
  reach(cells.find((cell) => pickable(places.get(cell.sku))) || cells[0]);
  grid.addEventListener("keydown", (event) => {
    const from = cells.find((cell) => buttons.get(cell.sku) === event.target);
    const next = from && neighbour(cells, from, event.key);
    if (!next) return;
    event.preventDefault();
    reach(next)?.focus();
  });
  const update = (chosen) => {
    for (const [sku, button] of buttons) button.setAttribute("aria-pressed", String(chosen.has(sku)));
  };
  update(picked);
  const frame = node("div", null, "map-frame");
  frame.append(grid);
  return { element: frame, update };
}
/** What the colours of a map mean and cost. */
export function mapLegend(map) {
  const list = node("ul", null, "map-legend");
  for (const [index, tier] of map.tiers.entries()) {
    const places = map.places.filter((place) => place.tier === tier.name);
    const row = node("li");
    const mark = node("span", null, "map-mark");
    mark.dataset.tier = String(index % TONES);
    const name = tier.name === tier.price ? tier.price : tier.name;
    row.append(mark, node("span", name));
    if (name !== tier.price) row.append(node("strong", tier.price));
    row.append(node("small", `${places.filter(pickable).length} free`, "muted"));
    list.append(row);
  }
  if (map.places.some((place) => !pickable(place))) {
    const row = node("li");
    row.append(node("span", null, "map-mark taken"), node("span", "Taken", "muted"));
    list.append(row);
  }
  return list;
}
/** The picked places, each with its price and a way to let it go. */
export function pickedList(map, picked, { asset, assets, toggle }) {
  const list = node("ul", null, "map-picked");
  for (const place of map.places.filter((value) => picked.has(value.sku))) {
    const tier = map.tiers.find((value) => value.name === place.tier);
    const option = tier.payment_options.find((value) => value.asset === asset);
    const row = node("li");
    const drop = node("button", null, "icon-button bare");
    drop.type = "button";
    drop.append(icon("close"));
    const label = map.minutes ? timeLabel(place.name, map.minutes) : place.name;
    drop.setAttribute("aria-label", `Let go of ${label}`);
    drop.addEventListener("click", () => toggle(place.sku));
    const name = node("span", label);
    if (tier.name !== tier.price) name.append(node("small", tier.name, "muted"));
    row.append(name, node("strong", option ? price(option, assets) : tier.price), drop);
    list.append(row);
  }
  return list;
}
