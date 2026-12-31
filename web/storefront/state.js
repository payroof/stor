// What every page of the storefront shares: the state, one operation at a time, and the ways
// from one page to another. The pages register what they do when something of it changes.
import { sectionAt, sectionPath } from "/sections.js";
import { rowsSkeleton } from "/skeleton.js";
import { el, emptyState, icon, node, notice, openDialog, request } from "/ui.js";

export const state = {
  // Settled once the first catalog is there, or can't be.
  ready: null,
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
  // What of the map is shown: a day of times, a month of nights, a block of seats.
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
const listeners = { catalog: [], busy: [], route: [] };
/** `on("busy", draw)`: called when an operation starts and ends. `on("catalog", draw)`: when
 *  the catalog and the bag were read. `on("route", show)`: when the address changed. */
export const on = (event, listener) => listeners[event].push(listener);
const tell = (event) => Promise.all(listeners[event].map((listener) => listener()));
// One operation at a time. The control that started it shows its progress
// (its spinner replaces the icon). Problems and confirmations are toasts.
export async function run(work, success = "") {
  if (state.busy) return;
  const trigger = document.activeElement?.closest?.("button");
  const focusLabel = trigger?.getAttribute("aria-label");
  state.busy = true;
  document.body.setAttribute("aria-busy", "true");
  trigger?.setAttribute("aria-busy", "true");
  tell("busy");
  try {
    await work();
    if (success) notice(success);
  } catch (error) {
    notice(error.message || "Connection interrupted. Refresh before paying.", true);
  } finally {
    state.busy = false;
    trigger?.removeAttribute("aria-busy");
    document.body.setAttribute("aria-busy", "false");
    tell("busy");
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
export async function openView(dialog, target, render) {
  const box = el(target);
  if (!box.childElementCount) box.append(rowsSkeleton());
  box.setAttribute("aria-busy", "true");
  openDialog(dialog);
  try {
    await state.ready;
    if (!state.catalog) throw new Error("Unavailable");
    await render();
  } catch (error) {
    box.replaceChildren(emptyState("alert", error.message || "Connection interrupted"));
  } finally {
    box.removeAttribute("aria-busy");
  }
}
// The catalog and the bag, as the key the bag names sees them.
export async function refresh() {
  state.catalog = await request("/v1/catalog");
  state.cart = await request("/v1/cart");
  // What is open to the reader may have changed.
  state.feed.at = 0;
  state.outlines.clear();
  tell("catalog");
}
// The section at this address (null: none of that name), and the one the visitor is in: on
// the page of a product or a post, the one it was reached from.
export const store = () => state.catalog.store;
export const atHand = () => sectionAt(store(), location.pathname);
export const lastSection = () => store().sections.find((section) => section.slug === state.section) || null;
export const pathOf = (section) => (section ? sectionPath(store(), section.slug) : "/");
/** The products of a section, in the order of the sheet. */
export const productsOf = (section) => {
  const all = new Map(state.catalog.products.map((product) => [product.sku, product]));
  return (section?.products || []).map((sku) => all.get(sku)).filter(Boolean);
};
/** The product at this address, when the catalog has one there. */
export const skuInURL = () => state.catalog.products.find((product) => product.path === location.pathname)?.sku || "";
// Shows which section this is in the header. With one there is nothing to switch to.
export function renderSwitch() {
  const { sections } = store();
  const current = lastSection();
  el("sections-open").hidden = sections.length < 2;
  el("sections-icon").replaceChildren(icon(current?.icon || "grid"));
  el("sections-current").textContent = current?.title || "Sections";
  el("sections-open").setAttribute("aria-label", `Sections${current ? `, now in ${current.title}` : ""}`);
}
export function navigate(url) {
  history.replaceState({ ...history.state, y: scrollY }, "");
  history.pushState({ from: location.pathname + location.hash }, "", url);
  return tell("route");
}
/** Shows what is at the address as it is now. */
export const reroute = () => tell("route");
// A way on from an address that leads nowhere.
export function homeLink() {
  const back = node("a", null, "button secondary");
  back.href = "/";
  back.dataset.nav = "";
  back.append(icon("back"), node("span", store().title));
  return back;
}
/** The way back, in the header where the store's mark is on its front pages: to `href`, or
 *  nowhere. A page reached from there is left by the browser's own Back, which returns to the
 *  place it was scrolled to. */
export function showBack(href = "", name = "") {
  el("back").hidden = !href;
  if (!href) return;
  el("back").href = href;
  el("back").title = `Back to ${name}`;
  el("back").setAttribute("aria-label", el("back").title);
}
/** Leads back to the section something is in, and shows that section in the header. */
export function backTo(section) {
  state.section = section?.slug || "";
  renderSwitch();
  showBack(pathOf(section), section?.title || store().title);
}
