// The storefront: loads the catalog and the bag, shows the page the address names, and lays
// out the products of a section.
import { listOf, showsProducts } from "/layouts.js";
import { tagsOf } from "/products.js";
import { itemAt, sectionTiles } from "/sections.js";
import { orderSkeleton, pageSkeleton } from "/skeleton.js";
import { el, emptyState, icon, initializeUI, node, notice, openDialog, parseAccessFragment, request, safeURL } from "/ui.js";
import { leaveFeed, loadPost, loadPosts } from "/feed.js";
import { keepOrder, leaveOrder, offerOrder, orderInURL, selectOrder } from "/orders.js";
import { openProduct } from "/product-page.js";
import {
  atHand,
  homeLink,
  navigate,
  on,
  productsOf,
  refresh,
  renderSwitch,
  run,
  skuInURL,
  state,
  store,
} from "/state.js";

initializeUI();
el("boot").replaceChildren(pageSkeleton(location));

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
el("sections-open").addEventListener("click", () => {
  el("sections-list").replaceChildren(sectionTiles(store(), state.section));
  openDialog("sections-dialog");
  el("sections-list").querySelector("[aria-current]")?.focus();
});
// Fewer than this are seen at once: no need to look for one.
const SEARCHED = 6;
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
// Each view has its own URL: a section (/{section}, and / for the front page), a product or a
// post (/{section}/{slug}) and one order (#order/<id>, with the page it was
// opened from kept underneath). History API navigation keeps Back and Forward, reloads and
// shared links working.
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
    leaveOrder();
    document.title = state.catalog.store.title;
    leaveFeed();
    const kept = back && Date.now() - state.feed.at < FEED_KEPT;
    if (page) renderSection(!!kept);
    if (page && back?.y) window.scrollTo(0, back.y);
    if (state.post) loadPost();
    if (state.sku) openProduct();
    return;
  }
  document.title = `#${id.slice(-6)} · ${state.catalog.store.title}`;
  if (state.order?.id === id) {
    keepOrder();
    return;
  }
  el("order-panel").hidden = true;
  el("boot").replaceChildren(orderSkeleton());
  el("boot").hidden = false;
  try {
    await selectOrder(id);
  } catch {
    if (orderInURL() !== id) return;
    history.replaceState(null, "", location.pathname);
    route();
    notice("This order isn't in this browser. Your access key can bring it back.", true);
  }
}
on("route", route);
on("catalog", renderCatalog);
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
el("search").addEventListener("input", renderCatalog);
document
  .querySelectorAll("[data-close]")
  .forEach((button) => button.addEventListener("click", () => el(button.dataset.close).close()));
// The catalog loads first: every page is drawn from it.
state.ready = run(load);
state.ready.then(() => {
  if (!state.catalog) return el("boot").replaceChildren(emptyState("alert", "Unavailable"));
  route();
  offerOrder();
});

