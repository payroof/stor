import { proof } from "/proof.js";
import { qr } from "/qr.js";
import {
  el,
  node,
  action,
  request,
  notice,
  price,
  paymentGroups,
  paymentOffers,
  paymentPicker,
  setStepper,
  unitLabel,
  copy,
  countdown,
  progressPercent,
  drawQR,
  openDialog,
  orderAssets,
  strayNotice,
  initializeUI,
  icon,
  confirmAction,
  setIconLabel,
  deliveryGroups,
  emptyState,
  safeURL,
  assetInfo,
  amount,
  defaultAsset,
  networkTone,
  orderState,
  tokenTone,
  parseAccessFragment,
  accessLabel,
  accessLimit,
  formatDuration,
  ACCESS_KEY,
  isPeriodic,
  keyTail,
  questionFields,
  saleLabel,
  unanswered,
  whenLabel,
} from "/ui.js";
import { article, plain } from "/markdown.js";
import { placing, postNode, postPath } from "/posts.js";
import {
  actionLabel,
  countable,
  gathers,
  kindOf,
  kindsOf,
  priceTerm,
  stockLabel,
} from "/products.js";

initializeUI();

const state = {
  catalog: null,
  cart: { items: [], groups: [] },
  busy: false,
  // The asset last chosen anywhere, and the one chosen for each payment group.
  asset: "",
  choices: {},
  // Which bag payments have their token and network chips open.
  payOpen: {},
  paying: "",
  view: "",
  order: null,
  sku: "",
  quantity: 1,
  // The payment entry picked on the product page.
  pick: null,
  // The question fields of the product page, with what the buyer typed.
  ask: null,
  // The type of product the shop shows, or all.
  kind: "",
  // The feed: the posts shown so far, where the next page starts, and how it went.
  feed: { posts: [], next: null, loading: false, failed: false, unlocked: false, at: 0 },
  // The post on its own page.
  post: "",
};
// An order is polled until it is delivered or failed. Once its payment window has
// ended it is polled slowly, since a payment made in time can still be heard of.
const final = new Set(["delivered", "failed"]);
const active = new Set(["creating", "awaiting_payment", "partial", "seen"]);
let pollTimer;
let orderGeneration = 0;
// The orders of this browser and of its access key, newest first.
const orders = async () => (await request("/v1/orders")).orders;
// One operation at a time. The control that started it shows its progress
// (its spinner replaces the icon). Problems and confirmations are toasts.
async function run(work, success = "") {
  if (state.busy) return;
  const trigger = document.activeElement?.closest?.("button");
  const focusLabel = trigger?.getAttribute("aria-label");
  state.busy = true;
  document.body.setAttribute("aria-busy", "true");
  trigger?.setAttribute("aria-busy", "true");
  renderCart();
  updateBuy();
  try {
    await work();
    if (success) notice(success);
  } catch (error) {
    notice(error.message || "Connection interrupted. Refresh before paying.", true);
  } finally {
    state.busy = false;
    trigger?.removeAttribute("aria-busy");
    document.body.setAttribute("aria-busy", "false");
    renderCart();
    updateBuy();
    if (focusLabel) {
      const button = [...document.querySelectorAll("button[aria-label]")].find(
        (value) =>
          value.getAttribute("aria-label") === focusLabel &&
          !value.disabled &&
          !value.closest("[hidden]") &&
          (!value.closest("dialog") || value.closest("dialog").open),
      );
      button?.focus();
    }
  }
}
// A dialog that shows what the server knows opens at once and is filled when the answer is
// in. Opened again, it shows what it had until then.
async function openView(dialog, target, render) {
  const box = el(target);
  if (!box.childElementCount) {
    const waiting = node("div", null, "loading");
    waiting.setAttribute("role", "status");
    waiting.setAttribute("aria-label", "Loading");
    waiting.append(spinner());
    box.append(waiting);
  }
  box.setAttribute("aria-busy", "true");
  openDialog(dialog);
  try {
    await ready;
    if (!state.catalog) throw new Error("Unavailable");
    await render();
  } catch (error) {
    box.replaceChildren(emptyState("alert", error.message || "Connection interrupted"));
  } finally {
    box.removeAttribute("aria-busy");
  }
}
// A seller's link may carry the buyer's access key in the fragment. It is sent to the
// server as the bag's key, then removed from the address bar and history.
async function adoptAccessKey() {
  const key = parseAccessFragment(location.hash);
  if (!key) {
    if (/^#access=/.test(location.hash)) {
      history.replaceState(history.state, "", location.pathname + location.search);
      return "That access key is not valid";
    }
    return "";
  }
  let problem = "";
  try {
    await request("/v1/cart", { method: "PATCH", body: { access: key } });
    state.adopted = true;
  } catch (error) {
    problem = error.message || "That access key is not valid";
  }
  history.replaceState(history.state, "", location.pathname + location.search);
  return problem;
}
// The catalog and the bag, as the key the bag names sees them.
async function refresh() {
  state.catalog = await request("/v1/catalog");
  state.cart = await request("/v1/cart");
  // What is open to the reader may have changed.
  state.feed.at = 0;
  renderCatalog();
}
async function load() {
  const problem = await adoptAccessKey();
  await refresh();
  const { title, description, website } = state.catalog.store;
  el("name").textContent = title;
  el("brand-name").textContent = title;
  el("description").textContent = description;
  el("description").hidden = !description;
  const site = website && safeURL(website);
  el("website").hidden = !site;
  if (site) {
    el("website").href = site;
    el("website").lastChild.textContent = new URL(site).host;
  }
  el("store-intro").hidden = !description && !site;
  el("store-status").hidden = state.catalog.status.status === "active";
  el("search-field").hidden = state.catalog.products.length <= 6;
  renderCart();
  if (problem) notice(problem, true);
  else if (state.adopted) notice("Your access key is in this browser now");
}
// Merchant photos load from their host without a referrer. A missing or broken one
// becomes the box icon. A photo is an image of the API's media list.
function photo(media, alt = "") {
  const src = media?.type === "image" ? safeURL(media.url) : null;
  if (!src) return icon("box");
  const image = node("img");
  image.alt = alt;
  image.loading = "lazy";
  image.decoding = "async";
  image.referrerPolicy = "no-referrer";
  image.addEventListener("error", () => image.replaceWith(icon("box")));
  image.src = src;
  return image;
}
const productPath = (sku) => `/p/${encodeURIComponent(sku)}`;
// What a product shows of its media: the images.
const pictures = (product) => (product?.images || []).filter((media) => media.type === "image");
// Cards or a compact list. The shopper's choice is remembered on this device.
function catalogView(view) {
  view = view === "list" ? "list" : "cards";
  try {
    localStorage.setItem("stor.catalog-view", view);
  } catch {}
  el("catalog").classList.toggle("product-list", view === "list");
  for (const button of el("catalog-view").querySelectorAll("[data-view]"))
    button.setAttribute("aria-pressed", String(button.dataset.view === view));
}
el("catalog-view").addEventListener("click", (event) => {
  const button = event.target.closest("[data-view]");
  if (button) catalogView(button.dataset.view);
});
try {
  catalogView(localStorage.getItem("stor.catalog-view"));
} catch {
  catalogView("cards");
}
// The tabs of a store that has both: its posts and its products. The front page is the one
// its layout names; the other has its own address.
const feedFirst = () => state.catalog.store.layout === "feed";
const shopPath = () => (feedFirst() ? "/shop" : "/");
const postsPath = () => (feedFirst() ? "/" : "/posts");
function renderTabs(view) {
  const { posts, layout } = state.catalog.store;
  const tabs = [
    [postsPath(), "Posts", "posts"],
    [shopPath(), layout === "plans" ? "Plans" : "Shop", "shop"],
  ];
  if (!feedFirst()) tabs.reverse();
  el("tabs").hidden = !posts || !state.catalog.products.length;
  el("tabs").replaceChildren(
    ...tabs.map(([href, label, name]) => {
      const link = node("a", label, "tab");
      link.href = href;
      link.dataset.nav = "";
      if (name === view) link.setAttribute("aria-current", "page");
      return link;
    }),
  );
}
// The price as the merchant wrote it ($25), or the first token's when there is none.
function costOf(product) {
  const [lead] = paymentOffers(product.payment_options, state.catalog.assets);
  if (!lead) return "–";
  return product.price || `${lead.amount} ${lead.unit}`;
}
function priceLine(product, className) {
  const line = node("span", costOf(product), className);
  const term = priceTerm(product.access);
  if (term) line.append(node("small", term));
  return line;
}
const soldOut = (product) => !accessLimit(product).buyable || product.on_sale === false;
function productCard(product) {
  const card = node("a", null, "product-card");
  card.href = productPath(product.sku);
  card.dataset.nav = "";
  card.dataset.kind = product.kind;
  const media = node("span", null, "product-media");
  const [cover] = pictures(product);
  media.append(cover ? photo(cover) : icon(kindOf(product).icon));
  if (soldOut(product)) card.classList.add("sold-out");
  const body = node("span", null, "product-body");
  body.append(node("h3", product.title, "product-title"));
  // Then what it costs and what is left, as two cells of a row. The tokens it can be paid
  // in, with their exact amounts, are on its page.
  const meta = node("span", null, "product-meta");
  const [stock, tone] = stockLabel(product);
  meta.append(priceLine(product, "cell product-price"));
  if (stock) meta.append(node("span", stock, `cell stock ${tone}`));
  body.append(meta);
  const groups = paymentGroups(product.payment_options, state.catalog.assets);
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
  card.append(media, body);
  return card;
}
// How many posts a product opens, in words.
const opensLabel = ({ opens }) => (opens ? `Opens ${opens} ${opens === 1 ? "post" : "posts"}` : "");
// A plan: all it says at once, to be compared with the ones beside it.
function planCard(product) {
  const card = node("article", null, "plan");
  if (soldOut(product)) card.classList.add("sold-out");
  const title = node("h3", product.title, "plan-title");
  const text = product.description ? article(product.description, placing()) : null;
  const [stock, tone] = stockLabel(product);
  const link = node("a", null, soldOut(product) ? "button secondary full" : "button full");
  link.href = productPath(product.sku);
  link.dataset.nav = "";
  link.append(node("span", soldOut(product) ? "See details" : actionLabel(product)));
  link.setAttribute("aria-label", `${link.textContent}: ${product.title}`);
  const opens = opensLabel(product);
  card.append(
    title,
    priceLine(product, "plan-price"),
    ...(text ? [text] : []),
    ...(opens ? [node("p", opens, "caption muted")] : []),
    ...(stock ? [node("p", stock, `plan-stock stock ${tone}`)] : []),
    link,
  );
  return card;
}
function renderKinds() {
  const kinds = kindsOf(state.catalog.products);
  if (!kinds.includes(state.kind)) state.kind = "";
  el("kinds").hidden = kinds.length < 2 || state.catalog.store.layout === "plans";
  el("kinds").replaceChildren(
    ...["", ...kinds].map((kind) => {
      const button = node("button", null, "kind");
      button.type = "button";
      button.setAttribute("aria-pressed", String(kind === state.kind));
      if (kind) button.append(icon(kindOf({ kind }).icon));
      button.append(node("span", kind ? kindOf({ kind }).name : "All"));
      button.addEventListener("click", () => {
        state.kind = kind;
        renderCatalog();
        el("kinds").querySelector('[aria-pressed="true"]')?.focus();
      });
      return button;
    }),
  );
}
// The products in the order of the sheet: the merchant decides what comes first.
function renderCatalog() {
  if (!state.catalog) return;
  renderKinds();
  const plans = state.catalog.store.layout === "plans";
  const search = el("search").value.trim().toLocaleLowerCase();
  const products = state.catalog.products
    .filter((p) => !state.kind || p.kind === state.kind)
    .filter((p) => `${p.title} ${p.description}`.toLocaleLowerCase().includes(search));
  const total = state.catalog.products.length;
  el("catalog").classList.toggle("plans", plans);
  el("catalog-view").hidden = plans || !total;
  el("catalog-count").hidden = plans;
  el("catalog-count").textContent = !total
    ? ""
    : products.length === total
      ? `${total} ${total === 1 ? "product" : "products"}`
      : `${products.length} of ${total} products`;
  if (!products.length) {
    const empty = emptyState(search ? "search" : "box", search ? "No matches" : "No products");
    empty.classList.add("catalog-empty");
    el("catalog").replaceChildren(empty);
    return;
  }
  el("catalog").replaceChildren(...products.map(plans ? planCard : productCard));
}
async function addProduct(product, count) {
  // What the product asks is answered before it goes in the bag, and kept on its line.
  const asked = product.questions?.length > 0;
  const answers = asked ? state.ask?.read() || [] : [];
  if (asked && unanswered(product.questions, answers))
    throw new Error("Answer the required questions first");
  const latest = await request("/v1/cart");
  const quantity = Math.min(
    100,
    (latest.items.find((item) => item.sku === product.sku)?.quantity || 0) + count,
  );
  state.cart = await request(`/v1/cart/${encodeURIComponent(product.sku)}`, {
    method: "PUT",
    body: asked ? { quantity, answers } : { quantity },
  });
  if (state.view) state.asset = state.view;
  state.quantity = 1;
}
// Goods stay in the bag until the buyer is done. Anything else is ready to be paid.
async function buyProduct(product, count) {
  await addProduct(product, count);
  if (gathers(product)) notice("Added to bag");
  else openBag();
}
function openBag() {
  renderCart();
  if (!el("cart-dialog").open) openDialog("cart-dialog");
}
// What opens a locked post: the post itself goes in the bag, a product is read about first.
function unlock(offer) {
  if (offer.kind !== "post") {
    navigate(productPath(offer.sku));
    return;
  }
  run(async () => {
    state.cart = await request(`/v1/cart/${encodeURIComponent(offer.sku)}`, {
      method: "PUT",
      body: { quantity: 1 },
    });
    openBag();
  });
}
function setQuantity(sku, quantity) {
  return run(async () => {
    state.cart = await request(
      `/v1/cart/${encodeURIComponent(sku)}`,
      quantity ? { method: "PUT", body: { quantity } } : { method: "DELETE" },
    );
  });
}
function stepper(label, symbol, handler, disabled) {
  const button = node("button", null, "icon-button");
  button.type = "button";
  setIconLabel(button, label, symbol);
  button.disabled = disabled;
  button.addEventListener("click", handler);
  return button;
}
// A bag is paid in as few orders as possible: items that share an asset form one
// payment group, and a bag whose items share none is paid in several, one per group.
const groupKey = (group) => group.skus.join(",");
function chosenOption(group) {
  const options = group.payment_options;
  return (
    options.find((option) => option.asset === state.choices[groupKey(group)]) ||
    options.find((option) => option.asset === state.asset) ||
    options.find(
      (option) =>
        option.asset === defaultAsset(paymentGroups(options, state.catalog?.assets)),
    ) ||
    options[0]
  );
}
function cartRow(item, asset, assets) {
  const product = state.catalog?.products.find((p) => p.sku === item.sku);
  const option = item.payment_options.find((p) => p.asset === asset) || item.payment_options[0];
  const periodic = isPeriodic(item.access);
  const row = node("div", null, "cart-row cart-item");
  const link = node("a", null, "cart-name");
  link.href = item.kind === "post" ? postPath(item.sku) : productPath(item.sku);
  link.dataset.nav = "";
  link.append(node("h3", item.title));
  if (option)
    link.append(node("small", price({ asset: option.asset, amount: option.unit_amount }, assets)));
  if (periodic) link.append(node("small", `${formatDuration(item.access, item.quantity)}${item.renewal ? " · renewal" : ""}`));
  else if (item.access === "lifetime") link.append(node("small", "Lifetime access"));
  if (item.on_sale === false)
    link.append(node("small", saleLabel(item) || "Not on sale", "cart-note"));
  else if (item.answered === false)
    link.append(node("small", "Needs your answers: open it to answer", "cart-note"));
  row.append(thumbnail(pictures(product)[0], item.title, item), link);
  if (option)
    row.append(
      node("p", price({ asset: option.asset, amount: option.line_total }, assets), "cart-line-price"),
    );
  const controls = node("div", null, "cart-controls");
  const quantity = node("div", null, "quantity-control");
  const most = Math.max(1, accessLimit(item).max);
  // The count can be typed: it is applied when the field is left or Enter is pressed.
  const field = node("input", null, "quantity-input");
  field.type = "number";
  field.min = "1";
  field.max = String(most);
  field.step = "1";
  field.inputMode = "numeric";
  field.value = String(item.quantity);
  field.disabled = state.busy;
  field.setAttribute("aria-label", periodic ? `Periods of ${item.title}` : `Quantity of ${item.title}`);
  field.addEventListener("change", () => {
    const typed = Math.floor(Number(field.value));
    const next = Math.min(most, typed);
    field.value = String(item.quantity);
    if (Number.isFinite(typed) && next >= 1 && next !== item.quantity) setQuantity(item.sku, next);
  });
  quantity.append(
    stepper(
      `Decrease quantity of ${item.title}`,
      "minus",
      () => setQuantity(item.sku, item.quantity - 1),
      state.busy,
    ),
    field,
    stepper(
      `Increase quantity of ${item.title}`,
      "plus",
      () => setQuantity(item.sku, item.quantity + 1),
      state.busy || item.quantity >= most,
    ),
  );
  controls.append(
    ...(countable(item) ? [quantity] : []),
    stepper(`Remove ${item.title}`, "trash", () => setQuantity(item.sku, 0), state.busy),
  );
  row.append(controls);
  return row;
}
// Asset, total and the button that pays one group.
function paySection(group, index, count, assets) {
  const key = groupKey(group);
  const option = chosenOption(group);
  const section = node("div", null, "checkout stack");
  // What pays, in one line; the token and network chips open under it on demand, so a
  // store with many tokens never pushes the bag's lines out of view.
  const groups = paymentGroups(group.payment_options, assets);
  const chosen = groups.flatMap((value) => value.options).find((value) => value.asset === option.asset);
  const symbol = groups.find((value) => value.options.includes(chosen))?.symbol || "";
  const choices = node("details", null, "pay-with");
  const several = group.payment_options.length > 1;
  choices.open = several && !!state.payOpen[key];
  choices.addEventListener("toggle", () => (state.payOpen[key] = choices.open));
  const summary = node("summary", null, "pay-with-summary");
  const current = node("span", null, "pay-with-current");
  const dot = node("span", null, "badge token");
  dot.dataset.tone = tokenTone(symbol);
  dot.setAttribute("aria-hidden", "true");
  current.append(dot, node("strong", symbol));
  if (chosen?.network) current.append(node("span", `on ${chosen.network}`, "muted"));
  summary.append(node("span", "Pay with", "caption muted"), current);
  if (several) {
    summary.append(node("span", "Change", "pay-with-change"));
  } else summary.tabIndex = -1;
  choices.append(
    summary,
    paymentPicker(
      groups,
      option.asset,
      (asset) => {
        state.choices[key] = asset;
        state.asset = asset;
        renderCart();
      },
      { name: `payment-${index}`, disabled: state.busy },
    ),
  );
  const total = node("div", null, "cart-total-row");
  total.append(node("span", "Total", "total-label"), node("strong", price(option, assets), "amount"));
  const title = count > 1 ? `Pay ${index + 1} of ${count}` : "Checkout";
  const pay = node("button", null, "button full");
  pay.type = "button";
  pay.append(icon("arrow"), node("span", title));
  pay.setAttribute("aria-label", title);
  // A line whose questions went unanswered (or changed since) is answered on its page.
  const waiting = group.skus.some(
    (sku) => state.cart.items.find((item) => item.sku === sku)?.answered === false,
  );
  pay.disabled = state.busy || state.catalog?.status.status !== "active" || waiting;
  if (state.busy && state.paying === key) pay.setAttribute("aria-busy", "true");
  pay.addEventListener("click", () => checkout(group, option.asset));
  section.append(choices, total, pay);
  return section;
}
// The key this bag renews or buys access for: the buyer's access says more.
function accessLine(key) {
  const line = node("div", null, "access-bag row between");
  line.append(icon("key"), node("span", `For access key …${keyTail(key)}`, "access-bag-text"));
  const manage = node("button", "Your access", "text-button");
  manage.type = "button";
  manage.disabled = state.busy;
  manage.addEventListener("click", () => {
    el("cart-dialog").close();
    openAccess();
  });
  line.append(manage);
  return line;
}
// Lines in a bordered sheet, numbered like its rows.
function sheetOf(rows) {
  const sheet = node("div", null, "cart-sheet");
  sheet.append(...rows);
  return sheet;
}
function renderCart() {
  const cart = state.cart;
  const assets = state.catalog?.assets;
  const count = cart.items.reduce((sum, item) => sum + item.quantity, 0);
  el("cart-count").textContent = String(count);
  el("cart-count").dataset.count = String(count);
  el("cart-open").setAttribute("aria-label", `Open bag, ${count} items`);
  el("cart").replaceChildren();
  if (cart.access && cart.items.some((item) => item.access)) el("cart").append(accessLine(cart.access));
  if (!cart.items.length) el("cart").append(emptyState("bag", "Your bag is empty"));
  el("cart-steps").hidden = !cart.items.length;
  setStepper(el("cart-steps"), ["current", "", "", ""]);
  const single = cart.groups.length === 1;
  cart.groups.forEach((group, index) => {
    const asset = chosenOption(group)?.asset;
    const rows = group.skus
      .map((sku) => cart.items.find((item) => item.sku === sku))
      .filter(Boolean)
      .map((item) => cartRow(item, asset, assets));
    if (single) {
      el("cart").append(sheetOf(rows));
      return;
    }
    // Several payments: each group is its own block with its own checkout.
    const block = node("section", null, "cart-group");
    const heading = node("h3", null, "cart-group-title");
    heading.append(icon("wallet"), node("span", `Payment ${index + 1} of ${cart.groups.length}`));
    block.append(heading, sheetOf(rows), paySection(group, index, cart.groups.length, assets));
    el("cart").append(block);
  });
  // Lines sold out since they were added are in no payment: shown to be removed.
  const grouped = new Set(cart.groups.flatMap((group) => group.skus));
  const gone = cart.items.filter((item) => !grouped.has(item.sku));
  if (gone.length) {
    const block = node("section", null, "cart-group");
    const heading = node("h3", null, "cart-group-title");
    heading.append(icon("alert"), node("span", "No longer available"));
    block.append(heading, sheetOf(gone.map((item) => cartRow(item, null, assets))));
    el("cart").append(block);
  }
  el("cart-summary").replaceChildren(...(single ? [paySection(cart.groups[0], 0, 1, assets)] : []));
  el("cart-summary").hidden = !single;
  el("clear").disabled = state.busy || !cart.items.length;
}
function checkout(group, asset) {
  return run(async () => {
    state.paying = groupKey(group);
    const altcha = await proof("/v1/altcha?purpose=checkout");
    const order = await request("/v1/checkout", {
      method: "POST",
      body: { asset, skus: group.skus, altcha },
    });
    el("cart-dialog").close();
    clearTimeout(pollTimer);
    orderGeneration++;
    renderOrder(order);
    await navigate(`${location.pathname}#order/${order.id}`);
    await refresh();
    // The rest of a split bag waits there for its own payment.
    if (state.cart.items.length) notice("The rest is still in your bag");
  }).finally(() => (state.paying = ""));
}
const gallery = { index: 0, count: 0, show: () => {} };
function stepGallery(by) {
  if (gallery.count > 1) gallery.show((gallery.index + by + gallery.count) % gallery.count);
}
el("product-gallery").addEventListener("keydown", (event) => {
  const by = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
  if (!by) return;
  event.preventDefault();
  stepGallery(by);
});
let swipeFrom = null;
el("product-image").addEventListener("pointerdown", (event) => (swipeFrom = event.clientX));
el("product-image").addEventListener("pointercancel", () => (swipeFrom = null));
el("product-image").addEventListener("pointerup", (event) => {
  if (swipeFrom !== null && Math.abs(event.clientX - swipeFrom) > 40)
    stepGallery(event.clientX < swipeFrom ? 1 : -1);
  swipeFrom = null;
});
function renderPayments(product) {
  const groups = paymentGroups(product.payment_options, state.catalog.assets);
  const options = groups.flatMap((group) => group.options);
  const wanted = state.view || state.asset || defaultAsset(groups);
  const pick = options.find((option) => option.asset === wanted) || options[0];
  state.pick = pick;
  const main = node("p", null, "price-main");
  // Exact amounts can carry up to 36 decimals: long ones get a smaller size.
  main.classList.toggle("long", pick.amount.length > 10);
  main.append(node("strong", pick.amount), node("span", pick.unit));
  const term = priceTerm(product.access);
  if (term) main.append(node("small", term, "price-network"));
  if (pick.network) main.append(node("small", `on ${pick.network}`, "price-network"));
  el("product-payments").replaceChildren(
    main,
    paymentPicker(
      groups,
      pick.asset,
      (asset) => {
        state.view = asset;
        renderPayments(product);
        updateBuy();
      },
      { name: "product-pay" },
    ),
  );
}
// What it is, what it gives, what is left and what it can be paid in, as a small table.
function renderFacts(product) {
  const groups = paymentGroups(product.payment_options, state.catalog.assets);
  const rows = [
    ["Type", kindOf(product).name, ""],
    ...(accessLabel(product.access)
      ? [["Access", product.access === "lifetime" ? "Lifetime" : formatDuration(product.access, 1), ""]]
      : []),
    ...(product.opens ? [["Includes", opensLabel(product), ""]] : []),
    ...(stockLabel(product)[0] ? [["Available", stockLabel(product)[0], ""]] : []),
    [
      "Accepts",
      groups
        .map((group) => {
          const networks = [...new Set(group.options.map((option) => option.network).filter(Boolean))];
          return networks.length ? `${group.symbol} on ${networks.join(", ")}` : group.symbol;
        })
        .join("\n"),
      "lines",
    ],
    ["SKU", product.sku, "mono"],
  ];
  el("product-facts").replaceChildren(
    ...rows.map(([name, value, kind]) => {
      const row = node("div", null, "fact");
      row.append(node("dt", name), node("dd", value, kind));
      return row;
    }),
  );
}
const currentProduct = () => state.catalog?.products.find((p) => p.sku === state.sku);
function renderProduct() {
  const product = currentProduct();
  el("product-found").hidden = !product;
  el("product-missing").hidden = !!product;
  const store = state.catalog.store.title;
  if (!product) {
    const back = node("a", null, "button secondary");
    back.href = shopPath();
    back.dataset.nav = "";
    back.append(icon("back"), node("span", store));
    el("product-missing").replaceChildren(emptyState("search", "Not found", back));
    document.title = store;
    return;
  }
  document.title = `${product.title} · ${store}`;
  el("product-back").href = shopPath();
  el("product-title").textContent = product.title;
  el("product-description").replaceChildren(
    ...(product.description ? [article(product.description, placing())] : []),
  );
  el("product-description").hidden = !product.description;
  // The main photo and, with several, thumbnails that switch it. A photo that fails to
  // load leaves a compact placeholder, and its thumbnail disappears.
  const photos = pictures(product);
  const multiple = photos.length > 1;
  el("product-thumbs").replaceChildren();
  if (multiple) el("product-image").setAttribute("tabindex", "0");
  else el("product-image").removeAttribute("tabindex");
  gallery.count = photos.length;
  gallery.show = (index) => {
    gallery.index = index;
    el("product-image").replaceChildren(
      photos.length
        ? photo(photos[index], `${product.title}, photo ${index + 1}`)
        : icon(kindOf(product).icon),
    );
    [...el("product-thumbs").children].forEach((thumb, position) =>
      thumb.setAttribute("aria-pressed", String(position === index)),
    );
  };
  if (multiple)
    photos.forEach((media, index) => {
      const thumb = node("button");
      thumb.type = "button";
      thumb.setAttribute("aria-label", `Photo ${index + 1}`);
      thumb.append(photo(media));
      thumb.addEventListener("click", () => gallery.show(index));
      el("product-thumbs").append(thumb);
    });
  gallery.show(0);
  // The questions, filled in with what the bag line has (answers to a changed set are void).
  const line = state.cart.items.find((item) => item.sku === product.sku);
  state.ask = questionFields(product.questions || [], line?.answers || []);
  el("product-asks").replaceChildren(state.ask.element);
  state.view = "";
  renderPayments(product);
  renderFacts(product);
  updateBuy();
}
function updateBuy() {
  const product = currentProduct();
  if (!product || el("product-view").hidden) return;
  const inBag = state.cart.items.find((item) => item.sku === product.sku)?.quantity || 0;
  const limit = accessLimit(product, inBag);
  const room = limit.max;
  const sale = saleLabel(product);
  // Before its date a product is shown, with when it goes on sale, and can't be bought.
  const closed = soldOut(product);
  const buyable =
    !state.busy && !closed && room > 0 && state.catalog.status.status === "active";
  state.quantity = Math.max(1, Math.min(state.quantity, room));
  const flags = [];
  const flag = (symbol, text, tone) => {
    const value = node("span", null, `pill ${tone}`);
    value.append(icon(symbol), node("span", text));
    flags.push(value);
  };
  const [stock, tone] = stockLabel(product);
  if (sale) flag("clock", sale, "warning");
  else if (closed) flag("alert", stock, "danger");
  else {
    if (limit.renewal) flag("refresh", stock, "success");
    else if (tone === "low") flag("alert", stock, "warning");
    if (inBag) flag("bag", countable(product) ? `${inBag} in bag` : "In your bag", "success");
  }
  el("product-status").replaceChildren(...flags);
  el("product-buy").hidden = closed;
  el("product-questions").hidden = closed || !product.questions?.length;
  // A file, or access for good, is bought once: nothing to count, and in the bag once.
  const counted = countable(product);
  const again = !counted && inBag > 0;
  const periods = limit.periodic;
  el("product-quantity").hidden = !counted;
  el("qty-value").textContent = periods
    ? formatDuration(product.access, state.quantity)
    : String(state.quantity);
  el("qty-value").closest(".quantity-control").setAttribute("aria-label", periods ? "Periods" : "Quantity");
  el("qty-minus").setAttribute("aria-label", periods ? "Decrease periods" : "Decrease quantity");
  el("qty-plus").setAttribute("aria-label", periods ? "Increase periods" : "Increase quantity");
  el("qty-minus").disabled = !buyable || state.quantity <= 1;
  el("qty-plus").disabled = !buyable || state.quantity >= room;
  // The line total in the token picked above, exact.
  let total = "";
  try {
    const { asset, option } = state.pick;
    const cost = (BigInt(option.amount) * BigInt(state.quantity)).toString();
    total = `Total ${price({ asset, amount: cost }, state.catalog.assets)}`;
  } catch {
    /* No exact total without an exact amount. */
  }
  el("product-total").textContent = closed ? "" : total;
  const label = again ? "Open the bag" : actionLabel(product);
  const symbol = again || gathers(product) ? "bag" : limit.renewal ? "refresh" : kindOf(product).icon;
  el("product-add").replaceChildren(icon(symbol), node("span", label));
  el("product-add").disabled = again ? state.busy : !buyable;
}
let expiryTimer;
function renderExpiry(order) {
  clearTimeout(expiryTimer);
  const left = Math.ceil((Date.parse(order.expires_at) - Date.now()) / 1000);
  const counting = ["awaiting_payment", "partial"].includes(order.status) && left > 0;
  el("payment-expiry").hidden = !counting;
  if (!counting) return;
  el("expiry-time").textContent = `${countdown(left)} left`;
  expiryTimer = setTimeout(() => (left > 1 ? renderExpiry(order) : renderOrder(order)), 1000);
}
// The address in monospace: its first six and last four characters stand out, the
// middle is muted. The whole value is the accessible name and what copy copies.
function showAddress(address) {
  const code = el("payment-address");
  if (!address) {
    code.removeAttribute("aria-label");
    code.textContent = "…";
    return;
  }
  code.setAttribute("aria-label", address);
  code.replaceChildren(
    node("b", address.slice(0, 6)),
    node("span", address.slice(6, -4)),
    node("b", address.slice(-4)),
  );
}
function thumbnail(media, label, product) {
  const frame = node("span", null, "thumb");
  frame.append(media ? photo(media) : icon(kindOf(product).icon));
  frame.setAttribute("aria-hidden", "true");
  frame.title = label;
  return frame;
}
function copyControl(label, value) {
  const button = node("button", null, "icon-button");
  button.type = "button";
  setIconLabel(button, label, "copy");
  button.addEventListener("click", () =>
    copy(value, button)
      .then(() => notice("Copied"))
      .catch((error) => notice(error.message, true)),
  );
  return button;
}
// A key with the ways to keep it: copied, or as a link that opens this store with it.
function keyBox(key) {
  const box = node("div", null, "stack");
  const line = node("div", null, "delivery-item");
  line.append(node("pre", key, "delivery"), copyControl("Copy access key", key));
  const link = action("Copy a link for another device", () =>
    copy(`${location.origin}/#access=${key}`, link)
      .then(() => notice("Copied. Open it on your other device"))
      .catch((error) => notice(error.message, true)),
  );
  box.append(
    line,
    node(
      "p",
      "Keep this key: it brings back what you bought on any device. Don't share it. It works in a few browsers at a time, and a new one signs out the oldest.",
      "muted access-help",
    ),
    link,
  );
  return box;
}
// Puts `key` in this browser, or takes the one there out (null).
const useKey = async (key) => {
  await request("/v1/cart", { method: "PATCH", body: { access: key } });
  await refresh();
};
// The access key an order granted.
function accessCard(order) {
  const key = order.access;
  const card = node("section", null, "delivery-card access-card");
  const head = node("div", null, "delivery-head");
  head.append(icon("key"), node("span", "Your access key"));
  card.append(head, keyBox(key));
  const renewable = (order.items || []).filter((item) => item.sku && isPeriodic(item.access));
  if (renewable.length) {
    const links = node("div", null, "row wrap access-renew");
    for (const item of renewable) links.append(renewButton(item, key, renewable.length > 1));
    card.append(links);
  }
  return card;
}
// Renewing buys for the key that has it, whichever this browser's bag names now.
function renewButton(item, key, named = false) {
  const button = node("button", null, "button secondary");
  button.type = "button";
  button.append(icon("refresh"), node("span", named ? `Renew ${item.title}` : "Renew"));
  button.setAttribute("aria-label", `Renew ${item.title}`);
  button.addEventListener("click", () =>
    run(async () => {
      if (state.cart.access !== key) await useKey(key);
      el("access-dialog").close();
      await navigate(productPath(item.sku));
    }),
  );
  return button;
}
// What a key holds, one row each, with when it ends.
function holding(item, key) {
  const row = node("li", null, "holding");
  const until = item.until ? `until ${whenLabel(item.until)}` : "for good";
  const text = node("div", null, "grow");
  text.append(node("strong", item.title || item.sku), node("small", item.active ? until : "Ended", "muted"));
  const chip = node("span", item.active ? "Active" : "Ended", "status-chip");
  chip.dataset.tone = item.active ? "success" : "warning";
  row.append(text, chip);
  const product = state.catalog.products.find((value) => value.sku === item.sku);
  if (product && isPeriodic(product.access)) row.append(renewButton(product, key));
  return row;
}
async function renderAccess() {
  const key = state.cart.access;
  if (!key) {
    el("access").replaceChildren(emptyState("key", "No access key in this browser yet"));
    return;
  }
  const { access } = await request("/v1/access", { key });
  const list = node("ul", null, "holdings");
  list.append(...access.map((item) => holding(item, key)));
  const forget = action("Forget this key here", async () => {
    const sure = await confirmAction(
      "Forget this key?",
      "What it holds closes in this browser. Keep a copy of the key to come back.",
      true,
      { confirm: "Forget" },
    );
    if (sure) run(async () => (await useKey(null), await renderAccess()), "Key forgotten");
  }, "button tertiary");
  el("access").replaceChildren(
    ...(access.length ? [list] : [node("p", "Nothing is paid for with this key yet.", "muted")]),
    keyBox(key),
    forget,
  );
}
const openAccess = () => openView("access-dialog", "access", renderAccess);
el("access-open").addEventListener("click", openAccess);
el("access-form").addEventListener("submit", (event) => {
  event.preventDefault();
  // A pasted link holds the key too.
  const typed = el("access-key").value.trim();
  const key = parseAccessFragment(typed.slice(Math.max(0, typed.indexOf("#")))) || typed;
  run(async () => {
    if (!ACCESS_KEY.test(key)) throw new Error("That is not an access key");
    const { access } = await request("/v1/access", { key });
    if (!access.length) throw new Error("This key holds nothing in this store");
    await useKey(key);
    el("access-key").value = "";
    await renderAccess();
    route();
  }, "Your access is back");
});
function renderOrder(order) {
  state.order = order;
  const { step, problem, title, help, tone, paying } = orderState(order);
  const delivered = order.status === "delivered";
  el("order-id").textContent = `#${order.id.slice(-6)}`;
  // The stepper shows where the order is. Its name is announced, and only a problem
  // or a next step is spelled out.
  el("order-status-title").textContent = title;
  el("order-status-title").dataset.tone = tone;
  el("order-help").dataset.tone = problem ? "problem" : "";
  // What arrived in another token or network is said, until the order is delivered.
  const notice = order.status === "delivered" ? null : strayNotice(order);
  el("order-help").textContent = notice || help;
  el("order-help").hidden = !(notice || help);
  setStepper(el("order-steps"), [
    "done",
    ...[0, 1, 2].map((position) =>
      position < step || (delivered && position === step)
        ? "done"
        : position === step
          ? problem
            ? "problem"
            : "current"
          : "",
    ),
  ]);
  const assets = orderAssets(order);
  const info = assetInfo(order.asset, assets);
  el("payment-area").hidden = !paying;
  el("payment-amount").replaceChildren(
    amount({ asset: order.asset, amount: order.remaining }, assets),
    node("span", unitLabel(info), "unit"),
  );
  // What has arrived of what is due: a partial payment counts, the rest is still to send.
  const partial = order.paid !== "0";
  el("payment-caption").textContent = partial ? "Send the remaining" : "Send exactly";
  el("payment-progress-box").hidden = !partial;
  if (partial) {
    el("payment-received").textContent = `${price({ asset: order.asset, amount: order.paid }, assets)} of ${price({ asset: order.asset, amount: order.amount }, assets)}`;
    el("payment-progress").value = progressPercent(order.paid, order.amount);
  }
  // The one network this payment counts on, and what happens to the same token sent on
  // another.
  const chain = order.chain.replace("eip155:", "");
  const network = info.network || `chain ${chain}`;
  el("payment-network").textContent = network;
  el("payment-network").dataset.tone = networkTone(order.asset);
  el("payment-network").title = `Send on ${info.network || "this network"} only (chain ID ${chain})`;
  el("payment-warning-text").textContent = `Send only on ${network}. Funds sent on another network are lost.`;
  showAddress(order.address);
  el("payment-atomic").textContent = `${order.remaining} · ${order.asset}`;
  const mayPay = paying && order.status !== "creating" && !!order.address;
  el("address-copy").disabled = !mayPay;
  el("amount-copy").disabled = !mayPay;
  // The QR code sits beside the payment details, never inside them: it is only drawn
  // once the address can be paid.
  el("payment-qr-card").hidden = true;
  if (mayPay) {
    try {
      drawQR(el("payment-qr"), qr(order.address));
      el("payment-qr-card").hidden = false;
    } catch {
      /* Full address remains visible and copyable. */
    }
  }
  renderExpiry(order);
  el("payment-details").replaceChildren(
    node("p", order.id, "mono"),
    node("p", new Date().toLocaleTimeString()),
  );
  if (order.transaction) el("payment-details").append(node("p", order.transaction, "mono"));
  el("order-summary").hidden = delivered;
  el("order-items").replaceChildren(
    ...(order.items || []).map((item) => {
      const row = node("li", null, "order-line");
      const name = node("span", item.title);
      name.append(
        node("small", isPeriodic(item.access) ? formatDuration(item.access, item.quantity) : countable(item) ? `× ${item.quantity}` : ""),
      );
      let total = "";
      try {
        total = price(
          { asset: order.asset, amount: (BigInt(item.unit_amount) * BigInt(item.quantity)).toString() },
          assets,
        );
      } catch {
        /* A line without an exact amount shows none. */
      }
      const asked = answersList(item);
      if (asked) name.append(asked);
      row.append(thumbnail(item.image, item.title, item), name, node("strong", total));
      return row;
    }),
  );
  el("order-total-label").textContent = order.transaction ? "Paid" : "Total";
  el("order-total").textContent = price({ asset: order.asset, amount: order.amount }, assets);
  // Delivery: one card per purchased item, holding each unit it delivered, then the key.
  el("delivery").hidden = !delivered;
  el("delivery").replaceChildren(
    ...(delivered ? deliveryGroups(order).map(deliveryCard) : []),
    ...(delivered && order.access ? [accessCard(order)] : []),
  );
}
function deliveryCard({ item, units }) {
  const card = node("section", null, "delivery-card");
  const head = node("div", null, "delivery-head");
  const name = node("span", item?.title || "Delivery");
  if (units.length > 1) name.append(node("small", `× ${units.length}`));
  head.append(thumbnail(item?.image, item?.title || "", item), name);
  card.append(head);
  // What the merchant wrote for the buyer beside the codes, and what the buyer told them.
  if (item?.instructions) {
    const text = node("p", null, "delivery-text");
    text.append(...plain(item.instructions));
    card.append(text);
  }
  const asked = item && answersList(item);
  if (asked) card.append(asked);
  for (const value of units.filter((unit) => unit.trim())) card.append(deliveryUnit(value, item));
  // A post is read where it is, and access may have opened some too.
  const product = state.catalog?.products.find((p) => p.sku === item?.sku);
  if (item?.kind === "post") card.append(pageLink(postPath(item.sku), "Read the post"));
  else if (product?.opens) card.append(pageLink(postsPath(), "Read the posts"));
  return card;
}
function pageLink(href, label) {
  const link = node("a", null, "button");
  link.href = href;
  link.dataset.nav = "";
  link.append(icon("post"), node("span", label));
  return link;
}
// One delivered unit: a link as the button that opens it, anything else as text to copy.
function deliveryUnit(value, item) {
  const unit = node("div", null, "delivery-item");
  const link = /\s/.test(value.trim()) ? null : safeURL(value.trim());
  if (link?.startsWith("https:")) {
    const open = node("a", null, "button grow");
    open.href = link;
    open.target = "_blank";
    open.rel = "noopener noreferrer";
    open.append(
      icon(item?.kind === "download" ? "download" : "external"),
      node("span", item?.kind === "download" ? "Download" : "Open link"),
    );
    unit.append(open);
  } else {
    const text = node("pre", null, "delivery");
    text.append(...plain(value));
    unit.append(text);
  }
  unit.append(copyControl("Copy delivery", value));
  return unit;
}
// The answers the buyer gave to an item's questions, one `Question: answer` line each.
function answersList(item) {
  const given = (item?.answers || []).filter((value) => value.answer);
  if (!given.length) return null;
  const list = node("ul", null, "order-answers");
  for (const { question, answer } of given) list.append(node("li", `${question}: ${answer}`));
  return list;
}
// Each view has its own URL: the front page (/), the shop (/shop) or the posts (/posts), a
// product (/p/<sku>), a post (/post/<id>) and one order (#order/<id>, with the page it was
// opened from kept underneath). History API navigation keeps Back and Forward, reloads and
// shared links working.
function orderInURL() {
  return /^#order\/(ord_[A-Za-z0-9_-]{1,120})$/.exec(location.hash)?.[1] || "";
}
const skuInURL = () => /^\/p\/([A-Za-z0-9._~-]{1,64})$/.exec(location.pathname)?.[1] || "";
const postInURL = () => /^\/post\/([A-Za-z0-9._~-]{1,64})$/.exec(location.pathname)?.[1] || "";
// The front page is the posts or the shop, as the store's layout says.
const homeView = () => {
  if (location.pathname === "/shop") return "shop";
  if (location.pathname === "/posts") return "posts";
  return feedFirst() ? "posts" : "shop";
};
function navigate(url) {
  history.replaceState({ ...history.state, y: scrollY }, "");
  history.pushState({ app: true }, "", url);
  return route();
}
// How long a feed can be returned to as it was, well within the life of its media links.
const FEED_KEPT = 10 * 60_000;
// `back` is the history entry returned to, when it is one: the page goes where it was left.
async function route(back = null) {
  if (!state.catalog) return;
  const id = orderInURL();
  state.sku = skuInURL();
  state.post = postInURL();
  const home = !state.sku && !state.post && homeView();
  el("home-view").hidden = !!id || !home;
  el("shop-view").hidden = home !== "shop";
  el("posts-view").hidden = home !== "posts";
  el("post-view").hidden = !!id || !state.post;
  el("product-view").hidden = !!id || !state.sku;
  el("order-panel").hidden = !id;
  window.scrollTo(0, 0);
  if (!id) {
    orderGeneration++;
    clearTimeout(pollTimer);
    clearTimeout(expiryTimer);
    state.order = null;
    document.title = state.catalog.store.title;
    postsGeneration++;
    const kept = back && Date.now() - state.feed.at < FEED_KEPT;
    if (home) renderTabs(home);
    if (home === "posts") {
      if (!feedFirst()) document.title = `Posts · ${state.catalog.store.title}`;
      if (!kept) loadPosts();
    }
    if (home && back?.y) window.scrollTo(0, back.y);
    if (state.post) loadPost();
    if (state.sku) {
      state.quantity = 1;
      renderProduct();
      el("product-title").focus({ preventScroll: true });
    }
    return;
  }
  document.title = `#${id.slice(-6)} · ${state.catalog.store.title}`;
  if (state.order?.id === id) {
    el("order-heading").focus();
    schedulePoll(orderGeneration);
    return;
  }
  await run(async () => {
    try {
      await selectOrder(id);
    } catch {
      history.replaceState(null, "", location.pathname);
      route();
      throw new Error("This order isn't in this browser. Your access key can bring it back.");
    }
  });
}
window.addEventListener("popstate", (event) => route(event.state || {}));
document.addEventListener("click", (event) => {
  const link = event.target.closest?.("a[data-nav]");
  if (
    !link ||
    event.defaultPrevented ||
    event.button ||
    event.metaKey ||
    event.ctrlKey ||
    event.shiftKey ||
    event.altKey
  )
    return;
  event.preventDefault();
  el("cart-dialog").close();
  navigate(link.getAttribute("href"));
});
el("order-back").addEventListener("click", () => {
  if (history.state?.app) history.back();
  else {
    history.replaceState(null, "", location.pathname);
    route();
  }
});
el("order-resume-open").addEventListener("click", () =>
  navigate(`${location.pathname}#order/${el("order-resume-open").dataset.id}`),
);
async function selectOrder(id, focus = true) {
  const generation = ++orderGeneration;
  clearTimeout(pollTimer);
  const order = await request(`/v1/orders/${encodeURIComponent(id)}`);
  if (generation !== orderGeneration) return;
  renderOrder(order);
  if (focus) el("order-heading").focus();
  schedulePoll(generation);
}
function schedulePoll(generation) {
  clearTimeout(pollTimer);
  if (document.hidden || !state.order || final.has(state.order.status)) return;
  pollTimer = setTimeout(async () => {
    if (generation !== orderGeneration) return;
    try {
      const order = await request(`/v1/orders/${encodeURIComponent(state.order.id)}`);
      if (generation !== orderGeneration) return;
      renderOrder(order);
    } catch {
      notice("Status unavailable. Don't pay again.", true);
    }
    if (generation === orderGeneration) schedulePoll(generation);
  }, active.has(state.order.status) ? 5000 : 15000);
}
// The feed is read from its first page each time it is opened, so the links to its media are
// fresh. More pages are added below it.
let postsGeneration = 0;
function renderPosts() {
  const { posts, next, loading, failed, unlocked } = state.feed;
  el("posts-more").hidden = !next;
  el("posts-more").disabled = loading;
  for (const button of el("feed-filter").children)
    button.setAttribute("aria-pressed", String((button.dataset.feed === "unlocked") === unlocked));
  if (posts.length) return;
  if (failed) el("posts").replaceChildren(emptyState("alert", "Unavailable"));
  else if (loading) {
    const waiting = node("p", null, "loading-text");
    waiting.append(spinner());
    el("posts").replaceChildren(waiting);
  } else el("posts").replaceChildren(emptyState("post", unlocked ? "Nothing unlocked yet" : "No posts yet"));
}
// What supports the store, beside its feed: its subscriptions and donations first.
function renderOffers() {
  const supports = (product) => ["subscription", "donation"].includes(product.kind);
  const products = state.catalog.products.filter((p) => supports(p) && !soldOut(p)).slice(0, 4);
  el("feed-offers").hidden = !feedFirst() || !products.length;
  el("feed-offers").replaceChildren(
    ...products.map((product) => {
      const card = node("a", null, "offer");
      card.href = productPath(product.sku);
      card.dataset.nav = "";
      const text = node("span", null, "offer-text");
      text.append(node("strong", product.title), priceLine(product, "offer-price"));
      const held = accessLimit(product).renewal;
      card.append(icon(kindOf(product).icon), text, node("span", held ? "Renew" : actionLabel(product), "offer-action"));
      return card;
    }),
  );
}
async function loadPosts(more = false) {
  const generation = ++postsGeneration;
  const { unlocked } = state.feed;
  if (!more) state.feed = { posts: [], next: null, loading: false, failed: false, unlocked, at: 0 };
  const feed = state.feed;
  feed.loading = true;
  feed.failed = false;
  renderOffers();
  renderPosts();
  try {
    const query = new URLSearchParams({ limit: "20" });
    if (more && feed.next) query.set("cursor", feed.next);
    if (unlocked) query.set("unlocked", "true");
    const page = await request(`/v1/posts?${query}`);
    if (generation !== postsGeneration) return;
    const added = page.posts.map((post) => postNode(post, { unlock }));
    if (more) el("posts").append(...added);
    else if (added.length) el("posts").replaceChildren(...added);
    feed.posts.push(...page.posts);
    feed.next = page.next;
    feed.at = Date.now();
    // Told apart only where there is something to unlock.
    if (!unlocked) el("feed-filter").hidden = !feed.posts.some((post) => !post.free);
  } catch (error) {
    if (generation !== postsGeneration) return;
    feed.failed = true;
    notice(error.message || "The posts are unavailable", true);
  } finally {
    if (generation === postsGeneration) {
      feed.loading = false;
      renderPosts();
    }
  }
}
async function loadPost() {
  const generation = ++postsGeneration;
  const store = state.catalog.store.title;
  el("post-back").href = postsPath();
  const waiting = node("p", null, "loading-text");
  waiting.append(spinner());
  el("post").replaceChildren(waiting);
  try {
    const post = await request(`/v1/posts/${encodeURIComponent(state.post)}`);
    if (generation !== postsGeneration) return;
    document.title = post.title ? `${post.title} · ${store}` : store;
    el("post").replaceChildren(postNode(post, { full: true, unlock }));
    el("post").querySelector("h1")?.focus({ preventScroll: true });
  } catch (error) {
    if (generation !== postsGeneration) return;
    const missing = error.status === 404;
    el("post").replaceChildren(emptyState(missing ? "search" : "alert", missing ? "Not found" : "Unavailable"));
    if (!missing) notice(error.message, true);
  }
}
function spinner() {
  const value = node("span", null, "spinner");
  value.setAttribute("role", "img");
  value.setAttribute("aria-label", "Loading");
  return value;
}
el("posts-more").addEventListener("click", () => loadPosts(true));
el("feed-filter").addEventListener("click", (event) => {
  const button = event.target.closest("[data-feed]");
  if (!button) return;
  state.feed.unlocked = button.dataset.feed === "unlocked";
  loadPosts();
});
el("search").addEventListener("input", renderCatalog);
el("cart-open").addEventListener("click", openBag);
document
  .querySelectorAll("[data-close]")
  .forEach((button) => button.addEventListener("click", () => el(button.dataset.close).close()));
el("clear").addEventListener("click", async () => {
  if (state.busy || !(await confirmAction("Empty bag?", "", true))) return;
  run(async () => {
    state.cart = await request("/v1/cart", { method: "DELETE" });
  });
});
el("qty-minus").addEventListener("click", () => {
  state.quantity--;
  updateBuy();
});
el("qty-plus").addEventListener("click", () => {
  state.quantity++;
  updateBuy();
});
el("product-add").addEventListener("click", () => {
  const product = currentProduct();
  if (!product) return;
  if (!countable(product) && state.cart.items.some((item) => item.sku === product.sku)) openBag();
  else run(() => buyProduct(product, state.quantity));
});
el("order-refresh").addEventListener("click", () => {
  if (state.order) run(() => selectOrder(state.order.id, false));
});
el("address-copy").addEventListener("click", () =>
  copy(state.order.address, el("address-copy"))
    .then(() => notice("Copied"))
    .catch((error) => notice(error.message, true)),
);
el("amount-copy").addEventListener("click", () => {
  const order = { asset: state.order.asset, amount: state.order.remaining };
  copy(amount(order, orderAssets(state.order)), el("amount-copy"))
    .then(() => notice("Copied"))
    .catch((error) => notice(error.message, true));
});
// The buyer's orders, newest first, as the rows of a sheet: the order, what it holds, what
// it cost and where it is. Each row opens that order.
function orderRow(order) {
  const { title, tone } = orderState(order);
  const row = node("tr");
  const open = action(
    "",
    () => {
      el("history-dialog").close();
      navigate(`${location.pathname}#order/${order.id}`);
    },
    "text-button",
  );
  open.append(icon("arrow"), node("span", `#${order.id.slice(-6)}`, "mono"));
  open.setAttribute("aria-label", `Open order ${order.id.slice(-6)}`);
  const first = order.items?.[0]?.title || "";
  const more = (order.items?.length || 0) - 1;
  const status = node("span", title, "status-chip");
  status.dataset.tone = tone;
  const [name, items, total, where] = ["th", "td", "td", "td"].map((tag) => node(tag));
  name.scope = "row";
  name.append(open);
  items.className = "wide-only";
  items.textContent = more > 0 ? `${first} +${more}` : first;
  total.className = "number";
  total.textContent = price({ asset: order.asset, amount: order.amount }, orderAssets(order));
  where.append(status);
  row.append(name, items, total, where);
  return row;
}
el("history-open").addEventListener("click", () =>
  openView("history-dialog", "history-list", async () => {
    const list = await orders();
    if (list.length) {
      const table = node("table", null, "sheet-table history-table");
      table.append(node("caption", "Your orders", "sr-only"));
      const head = node("tr");
      for (const [name, className] of [
        ["Order", ""],
        ["Items", "wide-only"],
        ["Total", "number"],
        ["Status", ""],
      ]) {
        const cell = node("th", name, className);
        cell.scope = "col";
        head.append(cell);
      }
      table.append(node("thead"), node("tbody"));
      table.tHead.append(head);
      table.tBodies[0].append(...list.map(orderRow));
      el("history-list").replaceChildren(table);
    } else el("history-list").replaceChildren(emptyState("tray", "No orders"));
  }),
);
document.addEventListener("visibilitychange", () => {
  if (document.hidden) clearTimeout(pollTimer);
  else schedulePoll(orderGeneration);
});
// An order still in progress is offered from the shop, not opened over it. The page doesn't
// wait for it: without an answer there is nothing to offer, and Orders says why.
async function offerOrder() {
  if (orderInURL()) return;
  const list = await orders().catch(() => []);
  const order = list.find((value) => active.has(value.status) && orderState(value).tone === "pending");
  if (!order) return;
  el("order-resume-text").textContent =
    order.status === "seen" ? "Confirming payment" : "Awaiting payment";
  el("order-resume-open").dataset.id = order.id;
  el("order-resume").hidden = false;
}
// The catalog loads first. The URL's view (a product, an order) is routed after that
// operation ends: an order's route() starts its own, and run() allows one at a time.
const ready = run(load);
ready.then(() => {
  if (!state.catalog) return el("catalog").replaceChildren(emptyState("alert", "Unavailable"));
  route();
  offerOrder();
});
