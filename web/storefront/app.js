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
  GIFT_LIMIT,
  LINE_LIMIT,
  isGift,
  isPeriodic,
  keyTail,
  questionFields,
  saleLabel,
  unanswered,
  whenLabel,
} from "/ui.js";
import { article, plain } from "/markdown.js";
import { fileNode, placing, postNode } from "/posts.js";
import { lessonNav, libraryRow, mediaCard, outlineNode, postTile, takeLink } from "/collections.js";
import { itemAt, sectionAt, sectionOf, sectionPath, sectionTiles } from "/sections.js";
import { lengthLabel, timePicker } from "/booking.js";
import {
  actionLabel,
  countable,
  dateParts,
  gathers,
  hasMap,
  hasOptions,
  isTimed,
  kindOf,
  openLabel,
  priceTerm,
  productOf,
  stockLabel,
  tagline,
  tagsOf,
} from "/products.js";
import {
  dateLeaf,
  listOf,
  opensLabel,
  photo,
  pictures,
  priceLine,
  progressBar,
  showsProducts,
  soldOut,
} from "/layouts.js";
import { commonOptions, mapLegend, pickable, pickedList, placeMap, totalOf } from "/map.js";
import {
  mapSkeleton,
  orderSkeleton,
  pageSkeleton,
  postsSkeleton,
  rowsSkeleton,
} from "/skeleton.js";

initializeUI();
el("boot").replaceChildren(pageSkeleton(location));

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
  // The SKU of the option picked there, or asked for by a link to it.
  option: "",
  // The map of a product sold by places, and the SKUs of those picked.
  map: null,
  picked: new Set(),
  // The day whose times are shown.
  day: "",
  // Goods as cards or a compact list.
  list: false,
  // The question fields of the product page, with what the buyer typed.
  ask: null,
  // The section last looked at, and the tag its products are narrowed to.
  section: "",
  tag: "",
  // The lessons of the course a post is in, by section.
  outlines: new Map(),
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
  if (!box.childElementCount) box.append(rowsSkeleton());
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
  state.outlines.clear();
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
  renderSwitch();
  renderCart();
  if (problem) notice(problem, true);
  else if (state.adopted) notice("Your access key is in this browser now");
}
// Goods as cards or a compact list. The shopper's choice is remembered on this device.
try {
  state.list = localStorage.getItem("stor.catalog-view") === "list";
} catch {}
function viewSwitch() {
  const group = node("div", null, "segmented");
  group.setAttribute("role", "group");
  group.setAttribute("aria-label", "View");
  for (const [label, symbol, list] of [
    ["Cards", "grid", false],
    ["List", "list", true],
  ]) {
    const button = node("button");
    button.type = "button";
    button.append(icon(symbol), node("span", label));
    button.setAttribute("aria-label", label);
    button.setAttribute("aria-pressed", String(state.list === list));
    button.addEventListener("click", () => {
      state.list = list;
      try {
        localStorage.setItem("stor.catalog-view", list ? "list" : "cards");
      } catch {}
      renderCatalog();
      el("view-switch").querySelector('[aria-pressed="true"]')?.focus();
    });
    group.append(button);
  }
  return group;
}
// The section at this address (null: none of that name), and the one the visitor is in: on
// the page of a product or a post, the one it was reached from.
const store = () => state.catalog.store;
const atHand = () => sectionAt(store(), location.pathname);
const lastSection = () => store().sections.find((section) => section.slug === state.section) || null;
const pathOf = (section) => (section ? sectionPath(store(), section.slug) : "/");
// Shows which section this is in the header. With one there is nothing to switch to.
function renderSwitch() {
  const { sections } = store();
  const current = lastSection();
  el("sections-open").hidden = sections.length < 2;
  el("sections-icon").replaceChildren(icon(current?.icon || "grid"));
  el("sections-current").textContent = current?.title || "Sections";
  el("sections-open").setAttribute("aria-label", `Sections${current ? `, now in ${current.title}` : ""}`);
}
el("sections-open").addEventListener("click", () => {
  el("sections-list").replaceChildren(sectionTiles(store(), state.section));
  openDialog("sections-dialog");
  el("sections-list").querySelector("[aria-current]")?.focus();
});
// Fewer than this are seen at once: no need to look for one.
const SEARCHED = 6;
const productsOf = (section) => {
  const all = new Map(state.catalog.products.map((product) => [product.sku, product]));
  return (section?.products || []).map((sku) => all.get(sku)).filter(Boolean);
};
function renderTags(products) {
  const tags = tagsOf(products);
  if (!tags.includes(state.tag)) state.tag = "";
  el("tags").hidden = tags.length < 2;
  el("tags").replaceChildren(
    ...["", ...tags].map((tag) => {
      const button = node("button", tag || "All", "kind");
      button.type = "button";
      button.setAttribute("aria-pressed", String(tag === state.tag));
      button.addEventListener("click", () => {
        state.tag = tag;
        renderCatalog();
        el("tags").querySelector('[aria-pressed="true"]')?.focus();
      });
      return button;
    }),
  );
}
// What a search looks through: all a product says of itself.
const wordsOf = (product) =>
  [
    product.title,
    product.description,
    ...(product.options || []).map((option) => option.name),
    ...(product.details || []).map((detail) => detail.value),
    ...(product.tags || []),
  ]
    .join(" ")
    .toLocaleLowerCase();
// The products of the section, laid out by its view, in the order of the sheet: the merchant
// decides what comes first. A section of posts has its products beside them instead.
function renderCatalog() {
  const section = state.catalog && atHand();
  el("shop-view").hidden = !section || !showsProducts(section.view) || !section.products.length;
  if (el("shop-view").hidden) return;
  const all = productsOf(section);
  renderTags(all);
  el("shop-tools").hidden = all.length <= SEARCHED;
  if (el("shop-tools").hidden) el("search").value = "";
  const search = el("search").value.trim().toLocaleLowerCase();
  const products = all
    .filter((product) => !state.tag || product.tags.includes(state.tag))
    .filter((product) => !search || wordsOf(product).includes(search));
  el("catalog-count").textContent = products.length === all.length ? "" : `${products.length} of ${all.length}`;
  el("view-switch").replaceChildren(...(section.view === "grid" ? [viewSwitch()] : []));
  if (!products.length) {
    const empty = emptyState("search", "No matches");
    empty.classList.add("catalog-empty");
    el("catalog").replaceChildren(empty);
    return;
  }
  el("catalog").replaceChildren(listOf(section.view, products, state.catalog.assets, { list: state.list }));
}
// What is being bought on the product page: the option picked, the product itself, or for
// one sold by places nothing until some are picked.
function chosen(product = currentProduct()) {
  if (!product) return null;
  if (hasMap(product)) return null;
  if (!hasOptions(product)) return product;
  const option =
    product.options.find((value) => value.sku === state.option) ||
    product.options.find((value) => value.renewal) ||
    product.options.find((value) => accessLimit(value).buyable) ||
    product.options[0];
  return option && { ...option, kind: product.kind, on_sale: product.on_sale, on_sale_from: product.on_sale_from };
}
// What the product asks is answered before it goes in the bag, and kept on its line.
function answersTo(product) {
  if (!product.questions?.length) return {};
  const answers = state.ask?.read() || [];
  if (unanswered(product.questions, answers)) {
    const at = product.questions.findIndex((question, index) => question.required && !answers[index]);
    state.ask?.inputs[at]?.focus();
    throw new Error("Answer the required questions first");
  }
  return { answers };
}
async function addProduct(product, count) {
  const given = answersTo(product);
  if (hasMap(product)) {
    const skus = [...state.picked];
    try {
      state.cart = await request("/v1/cart", { method: "POST", body: { skus, ...given } });
    } catch (error) {
      // Someone was quicker: the map shows what is still free.
      if (error.code === "inventory_unavailable") {
        await loadMap(product);
        throw new Error("One of these was just taken. Pick another");
      }
      throw error;
    }
    state.picked = new Set();
    renderPlaces(product);
  } else {
    const { sku } = chosen(product);
    const latest = await request("/v1/cart");
    const quantity = Math.min(
      isGift(product.kind) ? GIFT_LIMIT : LINE_LIMIT,
      (latest.items.find((item) => item.sku === sku)?.quantity || 0) + count,
    );
    state.cart = await request(`/v1/cart/${encodeURIComponent(sku)}`, {
      method: "PUT",
      body: { quantity, ...given },
    });
  }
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
    navigate(offer.path);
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
  const product = productOf(state.catalog?.products, item.sku);
  // One of the places on a map: there is no second of it.
  const line = { ...item, place: hasMap(product) };
  const option = item.payment_options.find((p) => p.asset === asset) || item.payment_options[0];
  const periodic = isPeriodic(item.access);
  const row = node("div", null, "cart-row cart-item");
  // What the store no longer lists has no page to lead to.
  const link = node(item.path ? "a" : "div", null, "cart-name");
  if (item.path) {
    link.href = item.path;
    link.dataset.nav = "";
  }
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
    ...(countable(line) ? [quantity] : []),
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
// The price of what is picked: in the token and on the network chosen, exact.
function renderPayments(product) {
  const map = hasMap(product) ? state.map : null;
  const offer = chosen(product) || product;
  const options = map ? commonOptions(map, state.picked) : offer.payment_options;
  const groups = paymentGroups(options, state.catalog.assets);
  const entries = groups.flatMap((group) => group.options);
  const wanted = state.view || state.asset || defaultAsset(groups);
  const pick = entries.find((option) => option.asset === wanted) || entries[0];
  state.pick = pick;
  if (!pick) {
    el("product-payments").replaceChildren(
      node("p", map && state.picked.size ? "These places can't be paid for together. Buy them one by one." : "No way to pay yet", "muted"),
    );
    return;
  }
  const main = node("p", null, "price-main");
  if (map && !state.picked.size) {
    main.append(priceLine(product, state.catalog.assets, "price-start"));
  } else {
    const cost = map ? amount({ asset: pick.asset, amount: totalOf(map, state.picked, pick.asset) }, state.catalog.assets) : pick.amount;
    // Exact amounts can carry up to 36 decimals: long ones get a smaller size.
    main.classList.toggle("long", cost.length > 10);
    main.append(node("strong", cost), node("span", pick.unit));
    const term = priceTerm(offer.access);
    if (term) main.append(node("small", term, "price-network"));
    if (pick.network) main.append(node("small", `on ${pick.network}`, "price-network"));
  }
  el("product-payments").replaceChildren(
    main,
    paymentPicker(
      groups,
      pick.asset,
      (asset) => {
        state.view = asset;
        renderPayments(product);
        renderPicked(product);
        updateBuy();
      },
      { name: "product-pay" },
    ),
  );
}
// The ways a product is sold, side by side: a size, an edition, how long.
function renderOptions(product) {
  const several = hasOptions(product);
  el("product-options").hidden = !several;
  if (!several) return el("product-options").replaceChildren();
  const current = chosen(product);
  state.option = current.sku;
  const list = node("div", null, `options${product.kind === "goods" ? " chips" : ""}`);
  list.setAttribute("role", "radiogroup");
  list.setAttribute("aria-label", "Options");
  for (const option of product.options) {
    const row = node("label", null, "option");
    const radio = node("input");
    radio.type = "radio";
    radio.name = "product-option";
    radio.value = option.sku;
    radio.checked = option.sku === current.sku;
    radio.addEventListener("change", () => {
      state.option = option.sku;
      state.quantity = 1;
      renderPayments(product);
      updateBuy();
    });
    const [stock, tone] = stockLabel({ ...option, kind: product.kind });
    const gone = !accessLimit(option).buyable;
    if (gone) row.classList.add("gone");
    const text = node("span", null, "option-text");
    text.append(node("strong", option.name));
    const until = gone && option.free_at ? `Free again ${whenLabel(option.free_at.slice(0, 10))}` : "";
    if (option.available != null || option.renewal) text.append(node("small", until || stock, `stock ${tone}`));
    const cost = node("span", option.price, "option-price");
    const term = priceTerm(option.access);
    if (term) cost.append(node("small", ` ${term}`));
    row.append(radio, text, cost);
    list.append(row);
  }
  el("product-options").replaceChildren(list);
}
// The map of a product sold by places. It is read each time the page is opened: what is
// free changes with every sale.
async function loadMap(product) {
  // A place asked for by a link to it (to renew it) comes picked.
  const asked = state.option;
  const map = await request(`/v1/products/${encodeURIComponent(product.sku)}/map`);
  if (state.sku !== product.sku) return;
  state.map = map;
  const free = new Set(map.places.filter(pickable).map((place) => place.sku));
  state.picked = new Set([...state.picked].filter((sku) => free.has(sku)));
  if (free.has(asked)) state.picked.add(asked);
  renderPlaces(product);
}
// As many as are bought at once: a bag holds 50 lines.
const PICKED_MOST = 20;
function renderPlaces(product) {
  const map = state.map;
  if (!map) return;
  const picking = { picked: state.picked, toggle: (sku) => togglePlace(product, sku) };
  const timed = isTimed(product);
  state.drawn = timed
    ? timePicker(map, { ...picking, day: state.day, choose: (day) => (state.day = day) })
    : placeMap(map, picking);
  el("product-map").replaceChildren(...(timed ? [] : [mapLegend(map)]), state.drawn.element);
  renderPicked(product);
  renderPayments(product);
  renderFacts(product);
  updateBuy();
}
function togglePlace(product, sku) {
  if (state.picked.has(sku)) state.picked.delete(sku);
  else if (state.picked.size >= PICKED_MOST) return notice(`At most ${PICKED_MOST} at once`, true);
  else state.picked.add(sku);
  state.drawn.update(state.picked);
  renderPayments(product);
  renderPicked(product);
  updateBuy();
}
function renderPicked(product) {
  const picked = hasMap(product) && state.map && state.picked.size > 0;
  el("product-picked").hidden = !hasMap(product) || !state.map;
  el("product-picked").replaceChildren(
    picked
      ? pickedList(state.map, state.picked, {
          asset: state.pick?.asset,
          assets: state.catalog.assets,
          toggle: (sku) => togglePlace(product, sku),
        })
      : node("p", kindOf(product).choose, "muted"),
  );
}
// What its seller says of it, what it gives, what is left and what it can be paid in, as a
// small table.
function renderFacts(product) {
  const groups = paymentGroups(product.payment_options, state.catalog.assets);
  const when = dateParts(product.date);
  const rows = [
    ...(isTimed(product) && state.map ? [["Each", lengthLabel(state.map.minutes), ""]] : []),
    ...(when ? [["Date", when.time ? `${when.long}, ${when.time}` : when.long, ""]] : []),
    ...(product.details || []).map(({ name, value }) => [name, value, ""]),
    ...(!product.choice && accessLabel(product.access)
      ? [["Access", product.access === "lifetime" ? "Lifetime" : formatDuration(product.access, 1), ""]]
      : []),
    ...(product.opens ? [["Includes", opensLabel(product), ""]] : []),
    ...(product.available != null && !product.campaign ? [["Available", stockLabel(product)[0], ""]] : []),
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
  ];
  el("product-facts").replaceChildren(
    ...rows.map(([name, value, kind]) => {
      const row = node("div", null, "fact");
      row.append(node("dt", name), node("dd", value, kind));
      return row;
    }),
  );
}
// A way on from an address that leads nowhere.
function homeLink() {
  const back = node("a", null, "button secondary");
  back.href = "/";
  back.dataset.nav = "";
  back.append(icon("back"), node("span", store().title));
  return back;
}
// Leads back to the section something is in, and shows that section in the header.
function backTo(id, section) {
  state.section = section?.slug || "";
  renderSwitch();
  el(id).href = pathOf(section);
  el(`${id}-label`).textContent = section?.title || store().title;
}
const currentProduct = () => state.catalog?.products.find((p) => p.sku === state.sku);
function renderProduct() {
  const product = currentProduct();
  el("product-found").hidden = !product;
  el("product-missing").hidden = !!product;
  const name = store().title;
  if (!product) {
    el("product-missing").replaceChildren(emptyState("search", "Not found", homeLink()));
    document.title = name;
    return;
  }
  document.title = `${product.title} · ${name}`;
  // Its type lays the page out (see layouts.css); a map takes the width it needs.
  el("product-view").dataset.kind = product.kind;
  el("product-view").dataset.choice = product.choice || "one";
  backTo("product-back", sectionOf(store(), { sku: product.sku }, state.section));
  el("product-title").textContent = product.title;
  const leaf = dateLeaf(product.date);
  el("product-date").hidden = !leaf;
  el("product-date").replaceChildren(...(leaf ? [leaf] : []));
  // Software is presented first: what it is in a line, and a way down to its price.
  const presented = product.kind === "software";
  const line = presented ? tagline(product.description, 220) : "";
  el("product-tagline").hidden = !line;
  el("product-tagline").textContent = line;
  el("product-jump").hidden = !presented || soldOut(product);
  el("product-jump-label").textContent = openLabel(product);
  el("product-jump-price").replaceChildren(priceLine(product, state.catalog.assets, ""));
  el("product-description").replaceChildren(
    ...(product.description ? [article(product.description, placing())] : []),
  );
  el("product-description").hidden = !product.description;
  el("product-gallery").hidden = !pictures(product).length && product.kind !== "goods";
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
  // A sample to hear or watch.
  const samples = (product.images || []).filter((media) => ["audio", "video"].includes(media.type) && safeURL(media.url));
  el("product-samples").hidden = !samples.length;
  el("product-samples").replaceChildren(...samples.map(fileNode));
  const goal = progressBar(product);
  el("product-goal").hidden = !goal;
  el("product-goal").replaceChildren(...(goal ? [goal] : []));
  // The questions, filled in with what the bag line has (answers to a changed set are void).
  const kept = state.cart.items.find((item) => (item.parent || item.sku) === product.sku);
  state.ask = questionFields(product.questions || [], kept?.answers || []);
  el("product-asks").replaceChildren(state.ask.element);
  state.view = "";
  state.map = null;
  state.day = "";
  state.picked = new Set();
  renderOptions(product);
  renderPayments(product);
  renderPicked(product);
  renderFacts(product);
  updateBuy();
  el("product-map").hidden = !hasMap(product);
  if (!hasMap(product)) return el("product-map").replaceChildren();
  el("product-map").replaceChildren(mapSkeleton());
  loadMap(product).catch((error) => {
    if (state.sku !== product.sku) return;
    const again = action("Try again", () => renderProduct());
    el("product-map").replaceChildren(emptyState("alert", error.message || "Unavailable", again));
  });
}
function updateBuy() {
  const product = currentProduct();
  if (!product || el("product-view").hidden) return;
  const map = hasMap(product);
  const places = state.picked.size;
  const offer = chosen(product) || product;
  const lines = state.cart.items.filter((item) => (item.parent || item.sku) === product.sku);
  const inBag = lines.reduce((sum, item) => sum + item.quantity, 0);
  const ofOffer = map ? 0 : lines.find((item) => item.sku === offer.sku)?.quantity || 0;
  const limit = accessLimit(offer, ofOffer);
  const room = map ? places : limit.max;
  const sale = saleLabel(product);
  // Before its date a product is shown, with when it goes on sale, and can't be bought.
  const closed = soldOut(product);
  const buyable =
    !state.busy && !closed && room > 0 && !!state.pick && state.catalog.status.status === "active";
  state.quantity = map ? 1 : Math.max(1, Math.min(state.quantity, room));
  const flags = [];
  const flag = (symbol, text, tone) => {
    const value = node("span", null, `pill ${tone}`);
    value.append(icon(symbol), node("span", text));
    flags.push(value);
  };
  const [stock, tone] = stockLabel(product);
  if (sale) flag("clock", sale, "warning");
  else if (closed) {
    flag("alert", stock, "danger");
    if (product.free_at) flag("clock", `Free again ${whenLabel(product.free_at.slice(0, 10))}`, "warning");
  } else {
    if (limit.renewal && !map) flag("refresh", "You have it", "success");
    else if (tone === "low") flag("alert", stock, "warning");
    if (inBag) flag("bag", countable(offer) && !map ? `${inBag} in bag` : "In your bag", "success");
  }
  el("product-status").replaceChildren(...flags);
  el("product-buy").hidden = closed;
  el("product-questions").hidden = closed || !product.questions?.length;
  // A file, or access for good, is bought once: nothing to count, and in the bag once.
  const counted = !map && countable(offer);
  const again = !map && !counted && ofOffer > 0;
  const periods = limit.periodic;
  el("product-quantity").hidden = !counted;
  // How many is typed too. How long is only stepped: it reads as a time.
  el("qty-value").hidden = !periods;
  el("qty-input").hidden = periods;
  el("qty-input").max = String(Math.max(1, room));
  el("qty-input").disabled = !buyable;
  if (document.activeElement !== el("qty-input")) el("qty-input").value = String(state.quantity);
  el("qty-value").textContent = periods
    ? formatDuration(offer.access, state.quantity)
    : String(state.quantity);
  el("qty-value").closest(".quantity-control").setAttribute("aria-label", periods ? "Periods" : "Quantity");
  el("qty-minus").setAttribute("aria-label", periods ? "Decrease periods" : "Decrease quantity");
  el("qty-plus").setAttribute("aria-label", periods ? "Increase periods" : "Increase quantity");
  el("qty-minus").disabled = !buyable || state.quantity <= 1;
  el("qty-plus").disabled = !buyable || state.quantity >= room;
  // The total in the token picked above, exact.
  let total = "";
  try {
    const { asset, option } = state.pick;
    const cost = map
      ? totalOf(state.map, state.picked, asset)
      : (BigInt(option.amount) * BigInt(state.quantity)).toString();
    if (!map || places) total = `Total ${price({ asset, amount: cost }, state.catalog.assets)}`;
  } catch {
    /* No exact total without an exact amount. */
  }
  el("product-total").textContent = closed ? "" : total;
  const label = again
    ? "Open the bag"
    : map
      ? places
        ? `${kindOf(product).action}${places > 1 ? ` · ${places}` : ""}`
        : kindOf(product).choose
      : actionLabel({ ...offer, kind: product.kind, opens: product.opens });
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
  const listed = (item) => productOf(state.catalog?.products, item.sku);
  const renewable = (order.items || []).filter((item) => item.sku && isPeriodic(item.access) && listed(item));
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
      state.option = item.sku;
      await navigate(productOf(state.catalog.products, item.sku).path);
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
  const product = productOf(state.catalog.products, item.sku);
  if (product && isPeriodic(product.access)) row.append(renewButton(item, key));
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
  // Where many orders are paid to one address, the amount is what names this one.
  el("payment-exact").hidden = !order.exact || partial;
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
  const mark = markOf(order);
  el("order-mark").hidden = !mark;
  if (mark) el("order-mark").textContent = `${price({ asset: order.asset, amount: mark }, assets)} of it tells your payment from others'`;
  // Delivery: one card per purchased item, holding each unit it delivered, then the key.
  el("delivery").hidden = !delivered;
  el("delivery").replaceChildren(
    ...(delivered ? deliveryGroups(order).map(deliveryCard) : []),
    ...(delivered && order.access ? [accessCard(order)] : []),
  );
}
// What an exact amount has over the price of what was bought, or "".
function markOf(order) {
  if (!order.exact) return "";
  try {
    const cost = order.items.reduce(
      (sum, item) => sum + BigInt(item.unit_amount) * BigInt(item.quantity),
      0n,
    );
    const mark = BigInt(order.amount) - cost;
    return mark > 0n ? mark.toString() : "";
  } catch {
    return "";
  }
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
  // The files as they are now: a new version is there for whoever bought an old one.
  if (item?.files?.length) {
    const files = node("div", null, "delivery-files");
    files.append(...item.files.filter((file) => safeURL(file.url)).map(takeLink));
    card.append(files);
  }
  for (const value of units.filter((unit) => unit.trim())) card.append(deliveryUnit(value, item));
  // A post is read where it is, and access may have opened some too.
  const product = productOf(state.catalog?.products, item?.sku);
  if (item?.kind === "post" && item.path) card.append(pageLink(item.path, "Read the post"));
  else if (product?.opens) {
    // The posts beside it, else the first there are.
    const beside = store().sections.filter((section) => section.posts);
    const section = beside.find((value) => value.products.includes(product.sku)) || beside[0];
    if (section) card.append(pageLink(pathOf(section), section.view === "course" ? "Start the course" : "See the posts"));
  }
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
// Each view has its own URL: a section (/{section}, and / for the front page), a product or a
// post (/{section}/{slug}) and one order (#order/<id>, with the page it was
// opened from kept underneath). History API navigation keeps Back and Forward, reloads and
// shared links working.
function orderInURL() {
  return /^#order\/(ord_[A-Za-z0-9_-]{1,120})$/.exec(location.hash)?.[1] || "";
}
// The product at this address, when the catalog has one there.
const skuInURL = () => state.catalog.products.find((product) => product.path === location.pathname)?.sku || "";
function navigate(url) {
  history.replaceState({ ...history.state, y: scrollY }, "");
  history.pushState({ app: true }, "", url);
  return route();
}
// The page of a section: what it is, its products, its posts.
function renderSection(kept) {
  const { title, sections, home } = store();
  const section = atHand();
  const front = section?.slug === home;
  // The front page has one address.
  if (front && location.pathname !== "/") history.replaceState(history.state, "", "/");
  if (state.section !== section?.slug) {
    state.tag = "";
    el("search").value = "";
    kept = false;
  }
  state.section = section?.slug || "";
  renderSwitch();
  if (!front) document.title = `${section?.title || "Not found"} · ${title}`;
  const { description, website } = store();
  el("store-intro").hidden = !front || (!description && !website);
  el("section-head").hidden = !section || sections.length < 2;
  el("section-name").textContent = section?.title || "";
  el("section-about").textContent = section?.description || "";
  el("section-about").hidden = !section?.description;
  el("section-missing").hidden = !!section;
  if (!section)
    el("section-missing").replaceChildren(
      sections.length ? emptyState("search", "Not found", homeLink()) : emptyState("store", "Nothing here yet"),
    );
  renderCatalog();
  const posts = !!section?.posts;
  el("posts-view").hidden = !posts;
  el("posts-view").dataset.view = section?.view || "";
  if (posts && !kept) loadPosts();
}
// How long a feed can be returned to as it was, well within the life of its media links.
const FEED_KEPT = 10 * 60_000;
// `back` is the history entry returned to, when it is one: the page goes where it was left.
async function route(back = null) {
  if (!state.catalog) return;
  el("boot").hidden = true;
  const id = orderInURL();
  state.sku = skuInURL();
  // What is no product's is a post's, or nobody's: the server knows.
  state.post = !state.sku && itemAt(location.pathname) ? location.pathname : "";
  const page = !state.sku && !state.post;
  el("home-view").hidden = !!id || !page;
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
    if (page) renderSection(!!kept);
    if (page && back?.y) window.scrollTo(0, back.y);
    if (state.post) loadPost();
    if (state.sku) {
      state.quantity = 1;
      renderProduct();
      state.option = chosen()?.sku || "";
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
  el("order-panel").hidden = true;
  el("boot").replaceChildren(orderSkeleton());
  el("boot").hidden = false;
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
  el("sections-dialog").close();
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
  el("boot").hidden = true;
  el("order-panel").hidden = false;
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
  else if (loading) el("posts").replaceChildren(...postsSkeleton().children);
  else el("posts").replaceChildren(emptyState("post", unlocked ? "Nothing unlocked yet" : "No posts yet"));
}
// The products a section of posts has beside them: what opens them, what supports them.
function renderOffers(section) {
  const beside = section && !showsProducts(section.view);
  const products = beside ? productsOf(section).filter((product) => !soldOut(product)) : [];
  el("feed-offers").hidden = !products.length;
  el("feed-offers").replaceChildren(
    ...products.map((product) => {
      const card = node("a", null, "offer");
      card.href = product.path;
      card.dataset.nav = "";
      const text = node("span", null, "offer-text");
      text.append(node("strong", product.title), priceLine(product, state.catalog.assets, "offer-price"));
      const held = accessLimit(product).renewal;
      card.append(icon(kindOf(product).icon), text, node("span", held ? "Renew" : openLabel(product), "offer-action"));
      return card;
    }),
  );
}
// How each view of posts draws one. A course is drawn whole (see `loadPosts`).
const drawn = {
  library: (post) => libraryRow(post, { unlock }),
  media: (post) => mediaCard(post, { unlock }),
  gallery: (post) => postTile(post),
};
const drawPost = (view, post) => (drawn[view] || ((value) => postNode(value, { unlock })))(post);
// The lessons of a course, in order and without what is in them.
async function outlineOf(slug) {
  if (!state.outlines.has(slug)) {
    const { posts } = await request(`/v1/posts?${new URLSearchParams({ section: slug, outline: "true" })}`);
    state.outlines.set(slug, posts);
  }
  return state.outlines.get(slug);
}
async function loadPosts(more = false) {
  const generation = ++postsGeneration;
  const { unlocked } = state.feed;
  if (!more) state.feed = { posts: [], next: null, loading: false, failed: false, unlocked, at: 0 };
  const section = atHand();
  const feed = state.feed;
  feed.loading = true;
  feed.failed = false;
  renderOffers(section);
  if (!more) el("feed-filter").hidden = !unlocked;
  renderPosts();
  try {
    if (section.view === "course") {
      state.outlines.delete(section.slug);
      const lessons = await outlineOf(section.slug);
      if (generation !== postsGeneration) return;
      feed.posts = lessons;
      feed.at = Date.now();
      el("posts").replaceChildren(outlineNode(lessons));
      return;
    }
    const query = new URLSearchParams({ limit: "20", section: section.slug });
    if (more && feed.next) query.set("cursor", feed.next);
    if (unlocked) query.set("unlocked", "true");
    const page = await request(`/v1/posts?${query}`);
    if (generation !== postsGeneration) return;
    const added = page.posts.map((post) => drawPost(section.view, post));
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
  const name = store().title;
  backTo("post-back", lastSection());
  el("post").replaceChildren(postsSkeleton(1));
  el("post-lessons").replaceChildren();
  try {
    const page = await request(`/v1/pages${state.post}`);
    if (generation !== postsGeneration) return;
    // Moved, or on sale since the catalog was read: its own address shows it.
    if (page.path !== location.pathname) history.replaceState(history.state, "", page.path + location.hash);
    if (page.kind !== "post") {
      if (!skuInURL()) await refresh();
      return skuInURL() ? route() : missingPost(true);
    }
    const post = await request(`/v1/posts/${encodeURIComponent(page.id)}`);
    if (generation !== postsGeneration) return;
    document.title = post.title ? `${post.title} · ${name}` : name;
    const section = sectionOf(store(), { section: post.section }, state.section);
    backTo("post-back", section);
    el("post").replaceChildren(postNode(post, { full: true, unlock }));
    el("post").querySelector("h1")?.focus({ preventScroll: true });
    // The way on is a convenience: without it the lesson is there all the same.
    if (section?.view !== "course") return;
    const lessons = await outlineOf(section.slug).catch(() => []);
    if (generation !== postsGeneration) return;
    el("post-lessons").replaceChildren(...[lessonNav(lessons, post.id)].filter(Boolean));
  } catch (error) {
    if (generation !== postsGeneration) return;
    missingPost(error.status === 404);
    if (error.status !== 404) notice(error.message, true);
  }
}
function missingPost(gone) {
  document.title = store().title;
  el("post").replaceChildren(emptyState(gone ? "search" : "alert", gone ? "Not found" : "Unavailable", homeLink()));
}
el("posts-more").addEventListener("click", () => loadPosts(true));
el("feed-filter").addEventListener("click", (event) => {
  const button = event.target.closest("[data-feed]");
  if (!button) return;
  state.feed.unlocked = button.dataset.feed === "unlocked";
  loadPosts();
});
// One thing plays at a time.
document.addEventListener(
  "play",
  (event) => {
    for (const player of document.querySelectorAll("audio, video")) if (player !== event.target) player.pause();
  },
  true,
);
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
el("product-jump").addEventListener("click", () => {
  el("product-buybox").scrollIntoView({ block: "center" });
  el("product-buybox").querySelector("input, button")?.focus({ preventScroll: true });
});
el("qty-minus").addEventListener("click", () => {
  state.quantity--;
  updateBuy();
});
el("qty-plus").addEventListener("click", () => {
  state.quantity++;
  updateBuy();
});
el("qty-input").addEventListener("input", () => {
  state.quantity = Math.max(1, Math.floor(Number(el("qty-input").value)) || 1);
  updateBuy();
});
el("qty-input").addEventListener("change", () => (el("qty-input").value = String(state.quantity)));
el("product-add").addEventListener("click", () => {
  const product = currentProduct();
  if (!product) return;
  const offer = chosen(product);
  if (offer && !countable(offer) && state.cart.items.some((item) => item.sku === offer.sku)) openBag();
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
  if (!state.catalog) return el("boot").replaceChildren(emptyState("alert", "Unavailable"));
  route();
  offerOrder();
});
