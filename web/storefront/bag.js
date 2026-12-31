// The bag: its lines, and one payment for each group of them that can be paid together.
import { framed } from "/picture.js";
import { countable, hasMap, kindOf, productOf } from "/products.js";
import { proof } from "/proof.js";
import {
  accessLimit,
  confirmAction,
  defaultAsset,
  el,
  emptyState,
  formatDuration,
  icon,
  isPeriodic,
  keyTail,
  node,
  notice,
  openDialog,
  paymentGroups,
  price,
  request,
  saleLabel,
  setIconLabel,
  setStepper,
} from "/ui.js";
import { pictures } from "/layouts.js";
import { openAccess } from "/access.js";
import { showOrder } from "/orders.js";
import { payWith } from "/pay-with.js";
import { navigate, on, refresh, run, state } from "/state.js";

export function openBag() {
  renderCart();
  if (!el("cart-dialog").open) openDialog("cart-dialog");
}
/** Puts one of what is bought once in the bag, and opens it. */
export const addToBag = (sku) =>
  run(async () => {
    state.cart = await request(`/v1/cart/${encodeURIComponent(sku)}`, { method: "PUT", body: { quantity: 1 } });
    openBag();
  });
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
      state.busy || item.quantity <= 1,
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
  const choices = payWith(group.payment_options, option.asset, (asset) => {
    state.choices[key] = asset;
    state.asset = asset;
    renderCart();
  }, { key, name: `payment-${index}` });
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
export function renderCart() {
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
    showOrder(order);
    await navigate(`${location.pathname}#order/${order.id}`);
    await refresh();
    // The rest of a split bag waits there for its own payment.
    if (state.cart.items.length) notice("The rest is still in your bag");
  }).finally(() => (state.paying = ""));
}
export function thumbnail(media, label, product) {
  const frame = framed(media, "thumb", { symbol: kindOf(product).icon });
  frame.setAttribute("aria-hidden", "true");
  frame.title = label;
  return frame;
}
on("busy", renderCart);
el("cart-open").addEventListener("click", openBag);
el("clear").addEventListener("click", async () => {
  if (state.busy || !(await confirmAction("Empty bag?", "", true))) return;
  run(async () => {
    state.cart = await request("/v1/cart", { method: "DELETE" });
  });
});
