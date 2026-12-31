// The buyer's access: what the key in this browser holds, and the ways to keep the key.
import { productOf } from "/products.js";
import {
  ACCESS_KEY,
  action,
  confirmAction,
  copy,
  el,
  emptyState,
  icon,
  isPeriodic,
  node,
  notice,
  parseAccessFragment,
  request,
  setIconLabel,
  whenLabel,
} from "/ui.js";
import { navigate, openView, refresh, reroute, run, state } from "/state.js";

export function copyControl(label, value) {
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
export function accessCard(order) {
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
export const openAccess = () => openView("access-dialog", "access", renderAccess);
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
    reroute();
  }, "Your access is back");
});
