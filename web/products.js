// How each type of product is spoken of: what it is called, the action that buys it, and
// what its remaining units are. The store's Type column decides; nothing here changes what
// is paid or delivered.
import { accessLimit, formatDuration, isPeriodic, parsePeriod, saleLabel } from "./ui.js";

const count = (one, many) => (n) => `${n} ${n === 1 ? one : many}`;
const kinds = {
  goods: { name: "Goods", icon: "box", action: "Add to bag", open: "In stock", left: (n) => `${n} in stock`, few: (n) => `Only ${n} left`, gone: "Sold out" },
  download: { name: "Downloads", icon: "download", action: "Get the download", open: "Instant delivery", left: (n) => `${n} left`, gone: "Sold out" },
  license: { name: "Licenses", icon: "key", action: "Get the license", open: "Instant delivery", left: (n) => `${n} left`, gone: "Sold out" },
  subscription: { name: "Subscriptions", icon: "users", action: "Subscribe", open: "Instant access", left: count("place left", "places left"), gone: "Full" },
  service: { name: "Services", icon: "chat", action: "Book", open: "Available", left: (n) => `${n} available`, gone: "Fully booked" },
  ticket: { name: "Tickets", icon: "ticket", action: "Get tickets", open: "Available", left: count("ticket left", "tickets left"), gone: "Sold out" },
  slot: { name: "Slots", icon: "flag", action: "Book the slot", open: "Free now", left: (n) => (n === 1 ? "Free now" : `${n} free now`), gone: "Taken" },
  donation: { name: "Support", icon: "heart", action: "Donate", open: "", left: (n) => `${n} left`, gone: "Closed" },
  post: { name: "Posts", icon: "post", action: "Buy this post", open: "Instant access", left: (n) => `${n} left`, gone: "Not for sale" },
};
/** What a product's type is called, and its icon. */
export const kindOf = (product) => kinds[product?.kind] || kinds.goods;
/** The label of the button that buys it. */
export const actionLabel = (product) =>
  accessLimit(product).renewal ? "Renew" : kindOf(product).action;
/** Goods gather in the bag. Anything else is usually bought alone, so its bag opens. */
export const gathers = (product) => (product?.kind || "goods") === "goods";
/** Whether a buyer picks how many: a file or access for good is bought once. */
export const countable = (product) =>
  isPeriodic(product?.access) || !(product?.access === "lifetime" || ["download", "post"].includes(product?.kind));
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
  if (product.kind === "slot") return [words.left(available), "in"];
  if (available < FEW) return [(words.few || words.left)(available), "low"];
  return [words.left(available), "in"];
}
/** The types among these products, in the order they first appear. */
export const kindsOf = (products) => [...new Set(products.map((product) => product.kind))];
