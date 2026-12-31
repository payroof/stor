// A section's products, laid out by its view: cards, covers on a shelf, pictures on a wall,
// plans to compare, events by their date, places by how many are free. Any type of product
// can stand in any of them.
import { article } from "./markdown.js";
import { placing } from "./posts.js";
import {
  byDate,
  dateParts,
  hasOptions,
  kindOf,
  openLabel,
  priceTerm,
  progressOf,
  stockLabel,
  tagline,
} from "./products.js";
import { accessLimit, icon, node, paymentGroups, paymentOffers, safeURL, tokenTone, whenLabel } from "./ui.js";

export const productPath = (sku) => `/p/${encodeURIComponent(sku)}`;
// What a product shows of its media: the images.
export const pictures = (product) => (product?.images || []).filter((media) => media.type === "image");
export const soldOut = (product) =>
  product.choice && product.open_choices > 0
    ? product.on_sale === false
    : !accessLimit(product).buyable || product.on_sale === false;

// Merchant photos load from their host without a referrer. While one is on its way its
// place is a skeleton; a missing or broken one becomes the box icon.
export function photo(media, alt = "") {
  const src = media?.type === "image" ? safeURL(media.url) : null;
  if (!src) return icon("box");
  const image = node("img");
  image.alt = alt;
  image.loading = "lazy";
  image.decoding = "async";
  image.referrerPolicy = "no-referrer";
  image.className = "coming";
  image.addEventListener("load", () => image.classList.remove("coming"));
  image.addEventListener("error", () => image.replaceWith(icon("box")));
  image.src = src;
  return image;
}
/** The price as the merchant wrote it ($25), or the first token's when there is none. */
export function costOf(product, assets) {
  const [lead] = paymentOffers(product.payment_options, assets);
  if (!lead) return "–";
  return product.price || `${lead.amount} ${lead.unit}`;
}
/** "from $20 / month". */
export function priceLine(product, assets, className) {
  const line = node("span", null, className);
  if (product.price_from) line.append(node("small", "from", "from"));
  line.append(node("span", costOf(product, assets)));
  const term = priceTerm(product.access);
  if (term) line.append(node("small", term));
  return line;
}
/** A day as a leaf of a calendar. */
export function dateLeaf(date) {
  const parts = dateParts(date);
  if (!parts) return null;
  const leaf = node("time", null, "date-leaf");
  leaf.setAttribute("datetime", date);
  leaf.append(node("span", parts.month), node("strong", parts.day), node("small", parts.weekday));
  return leaf;
}
/** The first facts of a product, their values alone. */
export function factLine(product, most = 3) {
  const values = (product.details || []).slice(0, most).map(({ name, value }) => {
    // A bare number says nothing without its name: "Pages 60", but "Main hall".
    const fact = node("span", /\p{L}{2}/u.test(value) ? value : `${name} ${value}`);
    fact.title = `${name}: ${value}`;
    return fact;
  });
  if (!values.length) return null;
  const line = node("p", null, "fact-line");
  line.append(...values);
  return line;
}
const opensLabel = ({ opens }) => (opens ? `Opens ${opens} ${opens === 1 ? "post" : "posts"}` : "");
export { opensLabel };

// A whole card or row leads to the product's page.
function card(product, className) {
  const value = node("a", null, className);
  value.href = productPath(product.sku);
  value.dataset.nav = "";
  value.dataset.kind = product.kind;
  if (soldOut(product)) value.classList.add("sold-out");
  return value;
}
function cover(product, className = "product-media") {
  const media = node("span", null, className);
  const [first] = pictures(product);
  media.append(first ? photo(first) : icon(kindOf(product).icon));
  return media;
}
function stockLine(product, className = "") {
  const [stock, tone] = stockLabel(product);
  return stock ? node("span", stock, `stock ${tone} ${className}`.trim()) : null;
}
const present = (...values) => values.filter(Boolean);
// What a card's button would say, drawn as one: the card itself is the link.
const call = (product) => node("span", soldOut(product) ? "See details" : openLabel(product), "call");

function goods(product, assets) {
  const value = card(product, "product-card");
  const body = node("span", null, "product-body");
  const meta = node("span", null, "product-meta");
  meta.append(priceLine(product, assets, "cell product-price"));
  const stock = stockLine(product, "cell");
  if (stock) meta.append(stock);
  body.append(node("h3", product.title, "product-title"));
  if (hasOptions(product)) {
    const options = node("span", null, "option-chips");
    for (const option of product.options.slice(0, 6))
      options.append(node("span", option.name, option.available === 0 ? "gone" : ""));
    if (product.options.length > 6) options.append(node("span", `+${product.options.length - 6}`));
    body.append(options);
  }
  body.append(meta);
  const groups = paymentGroups(product.payment_options, assets);
  if (groups.length) {
    const tokens = node("span", null, "product-tokens");
    tokens.setAttribute("aria-label", `Pay with ${groups.map((group) => group.symbol).join(", ")}`);
    for (const group of groups.slice(0, 3)) {
      const chip = node("span", group.symbol, "token-chip");
      chip.dataset.tone = tokenTone(group.symbol);
      tokens.append(chip);
    }
    if (groups.length > 3) tokens.append(node("span", `+${groups.length - 3}`, "token-more"));
    body.append(tokens);
  }
  value.append(cover(product), body);
  return value;
}
// Software is presented: a wide picture, what it is in a line, what it runs on.
function software(product, assets) {
  const value = card(product, "showcase");
  const body = node("span", null, "showcase-body");
  const text = tagline(product.description);
  const foot = node("span", null, "card-foot");
  foot.append(priceLine(product, assets, "big-price"), call(product));
  body.append(
    ...present(
      node("h3", product.title),
      text && node("span", text, "tagline"),
      factLine(product),
      foot,
    ),
  );
  value.append(cover(product, "showcase-media"), body);
  return value;
}
// A file stands by its cover, upright like a book.
function download(product, assets) {
  const value = card(product, "book");
  const body = node("span", null, "book-body");
  body.append(
    ...present(
      node("h3", product.title),
      factLine(product, 2),
      priceLine(product, assets, "product-price"),
    ),
  );
  value.append(cover(product, "book-cover"), body);
  return value;
}
// A plan says all it gives at once, to be compared with the ones beside it.
function subscription(product, assets) {
  const value = node("article", null, "plan");
  if (soldOut(product)) value.classList.add("sold-out");
  const link = node("a", null, soldOut(product) ? "button secondary full" : "button full");
  link.href = productPath(product.sku);
  link.dataset.nav = "";
  link.append(node("span", soldOut(product) ? "See details" : openLabel(product)));
  link.setAttribute("aria-label", `${link.textContent}: ${product.title}`);
  const opens = opensLabel(product);
  value.append(
    ...present(
      node("h3", product.title, "plan-title"),
      priceLine(product, assets, "plan-price"),
      hasOptions(product) && product.options.length > 1 && planOptions(product),
      product.description && article(product.description, placing()),
      opens && node("p", opens, "caption muted"),
      stockLine(product, "plan-stock"),
      link,
    ),
  );
  return value;
}
function planOptions(product) {
  const list = node("ul", null, "plan-options");
  for (const option of product.options) {
    const row = node("li");
    const cost = node("strong", option.price);
    cost.append(node("small", ` ${priceTerm(option.access)}`));
    row.append(node("span", option.name), cost);
    list.append(row);
  }
  return list;
}
// Work for hire: what is done, how long it takes, when it can be had.
function service(product, assets) {
  const value = card(product, "row-card");
  const body = node("span", null, "row-body");
  const text = tagline(product.description);
  body.append(
    ...present(node("h3", product.title), text && node("span", text, "tagline"), factLine(product)),
  );
  const side = node("span", null, "row-side");
  side.append(...present(priceLine(product, assets, "big-price"), stockLine(product), call(product)));
  value.append(cover(product, "row-media"), body, side);
  return value;
}
// An event stands by its date.
function ticket(product, assets) {
  const value = card(product, "row-card event");
  const parts = dateParts(product.date);
  const body = node("span", null, "row-body");
  const text = tagline(product.description);
  const facts = factLine(product) || node("p", null, "fact-line");
  if (parts?.time) facts.prepend(node("span", parts.time));
  body.append(
    ...present(
      node("h3", product.title),
      facts.childElementCount ? facts : null,
      text && node("span", text, "tagline"),
    ),
  );
  const side = node("span", null, "row-side");
  side.append(...present(priceLine(product, assets, "big-price"), stockLine(product), call(product)));
  value.append(dateLeaf(product.date) || cover(product, "row-media"), body, side);
  return value;
}
// A place to take for a while: how much of it is taken now, and when it is free again.
function slot(product, assets) {
  const value = card(product, "board");
  const total = product.choices || 0;
  const foot = node("span", null, "card-foot");
  foot.append(priceLine(product, assets, "big-price"), call(product));
  const text = tagline(product.description);
  value.append(
    ...present(
      cover(product, "board-media"),
      node("h3", product.title),
      text && node("span", text, "tagline"),
      factLine(product, 2),
      total > 1 && meter(total - (product.available ?? total), total),
      stockLine(product),
      product.free_at && node("small", `Free again ${whenLabel(product.free_at.slice(0, 10))}`, "muted"),
      foot,
    ),
  );
  return value;
}
/** A bar of cells, those taken filled. */
export function meter(taken, total) {
  const bar = node("span", null, "meter");
  bar.setAttribute("role", "img");
  bar.setAttribute("aria-label", `${taken} of ${total} taken`);
  const cells = Math.min(total, 24);
  for (let at = 0; at < cells; at++)
    bar.append(node("i", null, at < Math.round((taken * cells) / total) ? "on" : ""));
  return bar;
}
function donation(product, assets) {
  const value = card(product, "support");
  const text = tagline(product.description);
  const body = node("span", null, "row-body");
  body.append(...present(node("h3", product.title), text && node("span", text, "tagline")));
  const amounts = node("span", null, "option-chips");
  if (hasOptions(product))
    for (const option of product.options.slice(0, 4)) amounts.append(node("span", option.price));
  else amounts.append(priceLine(product, assets, ""));
  value.append(icon("heart"), body, amounts, call(product));
  return value;
}

// A goal and how much of it is there.
function campaign(product, assets) {
  const value = card(product, "campaign");
  const body = node("span", null, "campaign-body");
  const text = tagline(product.description);
  body.append(
    ...present(node("h3", product.title), text && node("span", text, "tagline"), progressBar(product), call(product)),
  );
  if (!product.campaign) body.append(priceLine(product, assets, "big-price"));
  value.append(cover(product, "campaign-media"), body);
  return value;
}
/** How far a campaign is. Past its goal the bar is full and the numbers go on. */
export function progressBar(product) {
  const progress = progressOf(product);
  if (!progress) return null;
  const frame = node("span", null, "goal");
  const numbers = node("span", null, "goal-numbers");
  numbers.append(node("strong", progress.raised), node("span", `of ${progress.goal}`, "muted"));
  const bar = node("progress", null, "goal-bar");
  bar.max = 100;
  bar.value = Math.min(100, progress.percent);
  bar.setAttribute("aria-label", `${progress.percent}% of the goal`);
  const foot = node("span", null, "goal-foot");
  foot.append(...[`${progress.percent}%`, progress.backers, progress.left].filter(Boolean).map((text) => node("span", text)));
  frame.append(numbers, bar, foot);
  return frame;
}
// A picture on a wall, whole, with its name and price under it.
function tile(product, assets) {
  const value = card(product, "wall-tile");
  const text = node("span", null, "wall-text");
  text.append(node("strong", product.title), priceLine(product, assets, "wall-price"));
  value.append(cover(product, "wall-media"), text);
  return value;
}

// How each view of products draws one, and what they stand in.
const views = {
  grid: { className: "product-grid", item: goods },
  list: { className: "rows", item: service },
  shelf: { className: "shelf", item: download },
  gallery: { className: "wall", item: tile },
  showcase: { className: "showcases", item: software },
  plans: { className: "plans", item: subscription },
  agenda: { className: "rows agenda", item: ticket, order: byDate },
  places: { className: "boards", item: slot },
  support: { className: "supports", item: donation },
  campaigns: { className: "campaigns", item: campaign },
};
/** Whether a view lays out products (the others lay out posts). */
export const showsProducts = (view) => view in views;
/** Products laid out by a view. `list` shows a grid as a compact list. */
export function listOf(view, products, assets, { list = false } = {}) {
  const { className, item, order = (value) => value } = views[view] || views.grid;
  const frame = node("div", null, className);
  if (view === "grid" && list) frame.classList.add("product-list");
  frame.append(...order(products).map((product) => item(product, assets)));
  return frame;
}
