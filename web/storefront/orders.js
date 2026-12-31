// The orders of this browser and of its access key: one on its page, and the list.
import { accessCard, copyControl } from "/access.js";
import { thumbnail } from "/bag.js";
import { takeLink } from "/collections.js";
import { plain } from "/markdown.js";
import { countable, productOf } from "/products.js";
import { qr } from "/qr.js";
import {
  action,
  amount,
  assetInfo,
  copy,
  countdown,
  deliveryGroups,
  drawQR,
  el,
  emptyState,
  formatDuration,
  icon,
  isPeriodic,
  networkTone,
  node,
  notice,
  orderAssets,
  orderState,
  price,
  progressPercent,
  request,
  safeURL,
  setStepper,
  strayNotice,
  unitLabel,
} from "/ui.js";
import { payWith } from "/pay-with.js";
import { navigate, on, openView, pathOf, run, state, store } from "/state.js";

// An order is polled until it is delivered or failed. Once its payment window has
// ended it is polled slowly, since a payment made in time can still be heard of.
const final = new Set(["delivered", "failed"]);
const active = new Set(["creating", "awaiting_payment", "partial", "seen"]);
let pollTimer;
let generation = 0;
let unheard = false;
// The orders of this browser and of its access key, newest first.
const orders = async () => (await request("/v1/orders")).orders;
let expiryTimer;
function renderExpiry(order) {
  clearTimeout(expiryTimer);
  const left = Math.ceil((Date.parse(order.expires_at) - Date.now()) / 1000);
  const counting = ["awaiting_payment", "partial"].includes(order.status) && left > 0;
  el("payment-expiry").hidden = !counting;
  if (!counting) return;
  el("expiry-time").textContent = `${countdown(left)} left`;
  // The order may have changed since: what is drawn at the end is the one there is then.
  expiryTimer = setTimeout(() => {
    if (state.order?.id !== order.id) return;
    if (left > 1) renderExpiry(state.order);
    else renderOrder(state.order);
  }, 1000);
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
// Until something is paid the buyer may change their mind: another token, another network.
// Drawn again only when it differs, so that a poll closes nothing under a finger.
let methodDrawn = "";
function renderMethod(order) {
  const options = order.payment_options || [];
  const now = JSON.stringify([order.id, order.asset, options, state.busy]);
  el("payment-method").hidden = options.length < 2;
  if (now === methodDrawn) return;
  methodDrawn = now;
  el("payment-method").replaceChildren(
    ...(options.length < 2
      ? []
      : [
          payWith(options, order.asset, (asset) => changeMethod(order.id, asset), {
            key: "order",
            name: "order-pay",
            assets: options.map((option) => option.asset_display),
          }),
        ]),
  );
}
on("busy", () => state.order && renderMethod(state.order));
const changeMethod = (id, asset) =>
  run(async () => {
    // An answer already on its way tells of the order as it was.
    const mine = ++generation;
    clearTimeout(pollTimer);
    try {
      const order = await request(`/v1/orders/${encodeURIComponent(id)}/payment`, { method: "PUT", body: { asset } });
      if (mine !== generation) return;
      state.payOpen.order = false;
      renderOrder(order);
      schedulePoll(mine);
    } catch (error) {
      // What is picked again is what the order still asks for.
      methodDrawn = "";
      if (mine === generation) await selectOrder(id, false).catch(() => schedulePoll(mine));
      throw error;
    }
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
  renderMethod(order);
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
    node("p", `Checked at ${new Date().toLocaleTimeString()}`),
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
export function orderInURL() {
  return /^#order\/(ord_[A-Za-z0-9_-]{1,120})$/.exec(location.hash)?.[1] || "";
}
export async function selectOrder(id, focus = true) {
  const mine = ++generation;
  clearTimeout(pollTimer);
  const order = await request(`/v1/orders/${encodeURIComponent(id)}`);
  if (mine !== generation) return;
  el("boot").hidden = true;
  el("order-panel").hidden = false;
  renderOrder(order);
  if (focus) el("order-heading").focus();
  schedulePoll(mine);
}
/** An order just made, shown without asking for it again. */
export function showOrder(order) {
  leaveOrder();
  renderOrder(order);
}
/** The order already on the page is still the one looked at. */
export function keepOrder() {
  el("order-heading").focus();
  schedulePoll(generation);
}
/** Another page is shown: nothing more is asked about the order that was. */
export function leaveOrder() {
  generation++;
  clearTimeout(pollTimer);
  clearTimeout(expiryTimer);
  state.order = null;
}
function schedulePoll(mine) {
  clearTimeout(pollTimer);
  if (document.hidden || !state.order || final.has(state.order.status)) return;
  const pending = active.has(state.order.status) && orderState(state.order).tone === "pending";
  pollTimer = setTimeout(async () => {
    if (mine !== generation) return;
    try {
      const order = await request(`/v1/orders/${encodeURIComponent(state.order.id)}`);
      if (mine !== generation) return;
      renderOrder(order);
      unheard = false;
    } catch {
      // Said once, not at every try.
      if (!unheard) notice("Status unavailable. Don't pay again.", true);
      unheard = true;
    }
    if (mine === generation) schedulePoll(mine);
  }, pending ? 5000 : 15000);
}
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
  else schedulePoll(generation);
});
// An order still in progress is offered from the shop, not opened over it. The page doesn't
// wait for it: without an answer there is nothing to offer, and Orders says why.
export async function offerOrder() {
  if (orderInURL()) return;
  const list = await orders().catch(() => []);
  const order = list.find((value) => active.has(value.status) && orderState(value).tone === "pending");
  if (!order) return;
  el("order-resume-text").textContent =
    order.status === "seen" ? "Confirming payment" : "Awaiting payment";
  el("order-resume-open").dataset.id = order.id;
  el("order-resume").hidden = false;
}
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
el("order-resume-open").addEventListener("click", () =>
  navigate(`${location.pathname}#order/${el("order-resume-open").dataset.id}`),
);
