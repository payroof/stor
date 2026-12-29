// How each type of product is spoken of: what it is called, the action that buys it, and
// what its remaining units are. The store's Type column decides; nothing here changes what
// is paid or delivered.
import { accessLimit, formatDuration, isPeriodic, parsePeriod, saleLabel } from "./ui.js";

const count = (one, many) => (n) => `${n} ${n === 1 ? one : many}`;
const kinds = {
  goods: { name: "Goods", icon: "box", action: "Add to bag", choose: "Choose", open: "In stock", left: (n) => `${n} in stock`, few: (n) => `Only ${n} left`, gone: "Sold out" },
  software: { name: "Software", icon: "app", action: "Buy", choose: "See the plans", open: "Instant delivery", left: (n) => `${n} left`, gone: "Sold out" },
  download: { name: "Downloads", icon: "download", action: "Get the download", choose: "Choose", open: "Instant delivery", left: (n) => `${n} left`, gone: "Sold out" },
  subscription: { name: "Subscriptions", icon: "users", action: "Subscribe", choose: "Choose a plan", open: "Instant access", left: count("place left", "places left"), gone: "Full" },
  service: { name: "Services", icon: "chat", action: "Book", choose: "Pick a time", open: "Available", left: (n) => `${n} available`, gone: "Fully booked" },
  ticket: { name: "Tickets", icon: "ticket", action: "Get tickets", choose: "Choose places", open: "Available", left: count("ticket left", "tickets left"), gone: "Sold out" },
  slot: { name: "Places", icon: "flag", action: "Book the place", choose: "Choose a place", open: "Free now", left: (n) => (n === 1 ? "Free now" : `${n} free now`), gone: "Taken" },
  donation: { name: "Support", icon: "heart", action: "Donate", choose: "Donate", open: "", left: (n) => `${n} left`, gone: "Closed" },
  post: { name: "Posts", icon: "post", action: "Buy this post", choose: "Buy this post", open: "Instant access", left: (n) => `${n} left`, gone: "Not for sale" },
};
/** What a product's type is called, and its icon. */
export const kindOf = (product) => kinds[product?.kind] || kinds.goods;
/** Whether it is bought by one of its options, or by places on its map. */
export const hasOptions = (product) => product?.choice === "options";
export const hasMap = (product) => product?.choice === "map";
/** The label of the button that buys it, and of the one that leads to its page. */
export const actionLabel = (product) =>
  accessLimit(product).renewal ? "Renew" : kindOf(product).action;
export const openLabel = (product) => {
  if (product?.renewal) return "Renew";
  const compared = ["software", "subscription"].includes(product?.kind);
  return hasMap(product) || (compared && hasOptions(product) && product.options.length > 1)
    ? kindOf(product).choose
    : kindOf(product).action;
};
/** Goods gather in the bag. Anything else is usually bought alone, so its bag opens. */
export const gathers = (product) => (product?.kind || "goods") === "goods";
/** Whether a buyer picks how many: a file or access for good is bought once, and so is a
 *  place on a map (unless it is held for a while: then how long). */
export const countable = (product) =>
  isPeriodic(product?.access) ||
  !(product?.access === "lifetime" || product?.place || ["download", "post"].includes(product?.kind));
/** What follows a price: "/ month", "/ 3 months", "one-time" or nothing. */
export function priceTerm(access) {
  if (access === "lifetime") return "one-time";
  const period = parsePeriod(access);
  if (!period) return "";
  return `/ ${period.count === 1 ? period.unit : formatDuration(access)}`;
}
// Fewer than this left is worth a warning.
const FEW = 10;
/** What is left, as a text and its tone: in, low (few, or not on sale yet) or out. */
export function stockLabel(product) {
  const { available = null } = product;
  const words = kindOf(product);
  const { buyable, renewal } = accessLimit(product);
  const sale = saleLabel(product);
  if (sale) return [sale, "low"];
  if (renewal) return ["You have it", "in"];
  if (!buyable) return [words.gone, "out"];
  if (available == null) return [words.open, "in"];
  // Of places that are drawn, how many are free says more than how many are left.
  if (hasMap(product)) return [`${available} of ${product.choices} free`, available < FEW && product.choices >= FEW * 2 ? "low" : "in"];
  if (product.kind === "slot") return [words.left(available), "in"];
  if (available < FEW) return [(words.few || words.left)(available), "low"];
  return [words.left(available), "in"];
}
/** The types among these products, in the order they first appear. */
export const kindsOf = (products) => [...new Set(products.map((product) => product.kind))];
/** Products by type, the types in that order. */
export const byKind = (products) =>
  kindsOf(products).map((kind) => [kind, products.filter((product) => product.kind === kind)]);
/** The product a SKU is of: its own, or that of an option or a place (`show~A5`). */
export const productOf = (products, sku) =>
  products?.find((product) => product.sku === sku) ||
  products?.find((product) => product.choice && String(sku).startsWith(`${product.sku}~`));

/** The parts of a date as its seller wrote it, by the clock there: no time zone is applied.
 *  "2026-12-31T19:30" -> { month: "Dec", day: "31", weekday: "Thu", year, time: "19:30" }. */
export function dateParts(value, locale) {
  const match = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}:\d{2})/.exec(String(value ?? ""));
  if (!match) return null;
  const date = new Date(Date.UTC(+match[1], +match[2] - 1, +match[3]));
  const part = (options) => new Intl.DateTimeFormat(locale, { timeZone: "UTC", ...options }).format(date);
  return {
    month: part({ month: "short" }),
    day: String(+match[3]),
    weekday: part({ weekday: "short" }),
    year: match[1],
    time: match[4] === "00:00" ? "" : match[4],
    long: part({ weekday: "long", day: "numeric", month: "long", year: "numeric" }),
  };
}
/** Those with a date first, the nearest at the top, then the others as they are listed. */
export const byDate = (products) =>
  [...products].sort((a, b) => (a.date || "9999").localeCompare(b.date || "9999"));
/** The first line of a description that is a sentence, without its Markdown: what a list
 *  says under a title. */
export function tagline(description, most = 160) {
  const line = String(description || "")
    .split("\n")
    .map((value) => value.trim())
    .find((value) => value && !/^(#|[-*+]\s|\d+[.)]\s|>|\||```|!\[|---)/.test(value));
  if (!line) return "";
  const text = line
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/<\/?[a-z]+>/gi, "")
    .replace(/(\*\*|__|~~|`|\*)/g, "");
  return text.length > most ? `${text.slice(0, most - 1).trimEnd()}…` : text;
}
