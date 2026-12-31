// How each type of product is spoken of: what it is called, the action that buys it, and
// what its remaining units are. The store's Type column decides; nothing here changes what
// is paid or delivered.
import { accessLimit, formatDuration, isGift, isPeriodic, parsePeriod, saleLabel } from "./ui.js";

const count = (one, many) => (n) => `${n} ${n === 1 ? one : many}`;
const kinds = {
  // `choose` is a button that leads to the choice, `pick` the heading over the options.
  goods: { name: "Goods", icon: "box", action: "Add to bag", choose: "Choose", pick: "Choose an option", open: "In stock", left: (n) => `${n} in stock`, few: (n) => `Only ${n} left`, gone: "Sold out" },
  software: { name: "Software", icon: "app", action: "Buy", choose: "See the plans", pick: "Choose a plan", open: "Instant delivery", left: (n) => `${n} left`, gone: "Sold out" },
  download: { name: "Downloads", icon: "download", action: "Get the download", choose: "Choose", pick: "Choose an edition", open: "Instant delivery", left: (n) => `${n} left`, gone: "Sold out" },
  subscription: { name: "Subscriptions", icon: "users", action: "Subscribe", choose: "Choose a plan", pick: "Choose a plan", open: "Instant access", left: count("place left", "places left"), gone: "Full" },
  service: { name: "Services", icon: "chat", action: "Book", choose: "Pick a time", pick: "Choose a package", open: "Available", left: (n) => `${n} available`, gone: "Fully booked" },
  booking: { name: "Bookings", icon: "calendar", action: "Book", choose: "Pick a time", pick: "Pick a time", open: "Available", left: (n) => `${n} available`, gone: "Fully booked" },
  ticket: { name: "Tickets", icon: "ticket", action: "Get tickets", choose: "Choose places", pick: "Choose a ticket", open: "Available", left: count("ticket left", "tickets left"), gone: "Sold out" },
  slot: { name: "Places", icon: "flag", action: "Book the place", choose: "Choose a place", pick: "Choose a place", open: "Free now", left: (n) => (n === 1 ? "Free now" : `${n} free now`), gone: "Taken" },
  donation: { name: "Support", icon: "heart", action: "Donate", choose: "Donate", pick: "Choose an amount", open: "", left: (n) => `${n} left`, gone: "Closed" },
  campaign: { name: "Campaigns", icon: "target", action: "Back this", choose: "Choose how much", pick: "Choose a reward", open: "", left: (n) => `${n} left`, gone: "Ended" },
  post: { name: "Posts", icon: "post", action: "Buy this post", choose: "Buy this post", pick: "Choose", open: "Instant access", left: (n) => `${n} left`, gone: "Not for sale" },
};
// A stay is spoken of by its days.
const nightly = { ...kinds.booking, choose: "Pick your dates", pick: "Pick your dates" };
/** What a product's type is called, and its icon. */
export const kindOf = (product) => (product?.choice === "nights" ? nightly : kinds[product?.kind] || kinds.goods);
/** Whether it is bought by one of its options, or by places on its map (times are places
 *  too). */
export const hasOptions = (product) => product?.choice === "options";
export const hasMap = (product) => product?.choice === "map" || isTimed(product);
export const isTimed = (product) => ["hours", "nights"].includes(product?.choice);
export const isNightly = (product) => product?.choice === "nights";
// Bought once, for the posts it opens: a course.
const opensPosts = (product) => product?.access === "lifetime" && product.opens > 0;
/** The label of the button that buys it, and of the one that leads to its page. */
export const actionLabel = (product) =>
  accessLimit(product).renewal ? "Renew" : opensPosts(product) ? "Get access" : kindOf(product).action;
export const openLabel = (product) => {
  if (product?.renewal) return "Renew";
  if (opensPosts(product)) return "Get access";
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
  isGift(product?.kind) ||
  !(product?.access === "lifetime" || product?.place || ["download", "post"].includes(product?.kind));
/** What follows a price: "/ month", "/ 3 months", "one-time" or nothing. */
export function priceTerm(access) {
  if (access === "lifetime") return "one-time";
  const period = parsePeriod(access);
  if (!period) return "";
  return `/ ${period.count === 1 ? period.unit : formatDuration(access)}`;
}
/** A count as it is read: "23,872". */
export const whole = (value) => new Intl.NumberFormat().format(value);
// Fewer than this left is worth a warning.
const FEW = 10;
/** What is left, as a text and its tone: in, low (few, or not on sale yet) or out. */
export function stockLabel(product) {
  const { available = null } = product;
  const words = kindOf(product);
  const { buyable, renewal } = accessLimit(product);
  const sale = saleLabel(product);
  if (sale) return [sale, "low"];
  if (product.on_sale === false) return [words.gone, "out"];
  if (renewal) return ["You have it", "in"];
  if (!buyable) return [words.gone, "out"];
  if (available == null) return [words.open, "in"];
  if (isTimed(product)) {
    const one = isNightly(product) ? "night" : "time";
    return [`${product.open_choices} ${product.open_choices === 1 ? one : `${one}s`} free`, "in"];
  }
  // Of places that are drawn, how many are free says more than how many are left.
  if (hasMap(product)) return [`${whole(available)} of ${whole(product.choices)} free`, available < FEW && product.choices >= FEW * 2 ? "low" : "in"];
  if (product.kind === "slot") return [words.left(available), "in"];
  if (available < FEW) return [(words.few || words.left)(available), "low"];
  return [words.left(available), "in"];
}
/** The tags among these products, those most of them have first. */
export function tagsOf(products) {
  const counts = new Map();
  for (const tag of products.flatMap((product) => product.tags || []))
    counts.set(tag, (counts.get(tag) || 0) + 1);
  return [...counts].sort((a, b) => b[1] - a[1]).map(([tag]) => tag);
}
/** An amount in the unit of a goal: "$1,234.50", "0.25 ETH". */
export function moneyLabel(amount, unit, locale) {
  const number = Number(amount) || 0;
  if (String(unit).toUpperCase() !== "USD")
    return `${new Intl.NumberFormat(locale, { maximumFractionDigits: 6 }).format(number)} ${unit}`;
  const cents = Number.isInteger(number) ? 0 : 2;
  return `$${new Intl.NumberFormat(locale, { minimumFractionDigits: cents, maximumFractionDigits: cents }).format(number)}`;
}
/** How a campaign is doing: what is raised of what, in percent (never 100 before the goal is
 *  met), and how long is left. */
export function progressOf({ campaign, on_sale_until: until, on_sale: open }, now = Date.now()) {
  if (!campaign) return null;
  const goal = Number(campaign.goal);
  const percent = goal > 0 ? Math.floor((campaign.raised / goal) * 100) : 0;
  const days = until ? Math.ceil((Date.parse(until) - now) / 86_400_000) : null;
  return {
    percent,
    raised: moneyLabel(campaign.raised, campaign.unit),
    goal: moneyLabel(campaign.goal, campaign.unit),
    backers: `${campaign.backers} ${campaign.backers === 1 ? "backer" : "backers"}`,
    left: days === null ? "" : days <= 0 ? "Ended" : open === false ? "" : `${days} ${days === 1 ? "day" : "days"} left`,
  };
}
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
