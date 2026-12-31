// The pages of a store: where each is, and the menu that leads from one to another.
import { showsProducts } from "./layouts.js";
import { icon, node } from "./ui.js";

// Colours the pages are told apart by in the menu, in order (see layouts.css).
const TONES = 6;

/** The address of a section: the front page has the store's own. */
export const sectionPath = (store, slug) => (slug === store.home ? "/" : `/${slug}`);
/** The section at an address, or null when there is none of that name. */
export function sectionAt(store, pathname) {
  const slug = /^\/([a-z0-9-]*)\/?$/.exec(pathname)?.[1];
  if (slug === undefined) return null;
  return (store.sections || []).find((section) => section.slug === (slug || store.home)) || null;
}
/** The parts of the address of a product or a post, or null when it is another page's. */
export function itemAt(pathname) {
  const match = /^\/([a-z0-9-]{1,40})\/([A-Za-z0-9._~-]{1,64})$/.exec(pathname);
  return match && { section: match[1], slug: match[2] };
}
/** The section a product or a post is reached from: the one just left when it is there,
 *  else the first that shows it. */
export function sectionOf(store, { sku = "", section = "" }, last = "") {
  const holds = (value) => value.slug === section || value.products.includes(sku);
  const sections = (store.sections || []).filter(holds);
  // A product is at home where products are shown, and a guest beside posts.
  const own = (value) => !sku || showsProducts(value.view);
  return sections.find((value) => value.slug === last) || sections.find(own) || sections[0] || null;
}
/** "8 products · 3 posts". */
export function holdsLabel({ products = [], posts = 0 } = {}) {
  const count = (n, one) => n > 0 && `${n} ${one}${n === 1 ? "" : "s"}`;
  return [count(products.length, "product"), count(posts, "post")].filter(Boolean).join(" · ");
}
/** The menu: a tile for each section, with its icon and what it is about. */
export function sectionTiles(store, current = "") {
  const list = node("nav", null, "section-tiles");
  list.setAttribute("aria-label", "Sections");
  for (const [index, section] of store.sections.entries()) {
    const tile = node("a", null, "section-tile");
    tile.href = sectionPath(store, section.slug);
    tile.dataset.nav = "";
    tile.dataset.tier = String(index % TONES);
    if (section.slug === current) tile.setAttribute("aria-current", "page");
    const mark = node("span", null, "section-mark");
    mark.append(icon(section.icon));
    const text = node("span", null, "section-text");
    text.append(node("strong", section.title));
    if (section.description) text.append(node("span", section.description, "section-about"));
    text.append(node("small", holdsLabel(section), "muted"));
    tile.append(mark, text);
    list.append(tile);
  }
  return list;
}
