// The posts of a section, laid out by its view, and a post on its own page.
import { addToBag } from "/bag.js";
import { lessonNav, libraryRow, mediaCard, outlineNode, postTile } from "/collections.js";
import { priceLine, showsProducts, soldOut } from "/layouts.js";
import { postNode } from "/posts.js";
import { kindOf, openLabel } from "/products.js";
import { sectionOf } from "/sections.js";
import { postsSkeleton } from "/skeleton.js";
import { accessLimit, el, emptyState, icon, node, notice, request } from "/ui.js";
import {
  atHand,
  backTo,
  homeLink,
  lastSection,
  navigate,
  productsOf,
  refresh,
  reroute,
  skuInURL,
  state,
  store,
} from "/state.js";

// The feed is read from its first page each time it is opened, so the links to its media are
// fresh. More pages are added below it.
let generation = 0;
/** Another page is shown: an answer still on its way is for nobody. */
export const leaveFeed = () => generation++;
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
export async function loadPosts(more = false) {
  const mine = ++generation;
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
      if (mine !== generation) return;
      feed.posts = lessons;
      feed.at = Date.now();
      el("posts").replaceChildren(outlineNode(lessons));
      return;
    }
    const query = new URLSearchParams({ limit: "20", section: section.slug });
    if (more && feed.next) query.set("cursor", feed.next);
    if (unlocked) query.set("unlocked", "true");
    const page = await request(`/v1/posts?${query}`);
    if (mine !== generation) return;
    const added = page.posts.map((post) => drawPost(section.view, post));
    if (more) el("posts").append(...added);
    else if (added.length) el("posts").replaceChildren(...added);
    feed.posts.push(...page.posts);
    feed.next = page.next;
    feed.at = Date.now();
    // Told apart only where there is something to unlock.
    if (!unlocked) el("feed-filter").hidden = !feed.posts.some((post) => !post.free);
  } catch (error) {
    if (mine !== generation) return;
    feed.failed = true;
    notice(error.message || "The posts are unavailable", true);
  } finally {
    if (mine === generation) {
      feed.loading = false;
      renderPosts();
    }
  }
}
export async function loadPost() {
  const mine = ++generation;
  const name = store().title;
  backTo("post-back", lastSection());
  el("post").replaceChildren(postsSkeleton(1));
  el("post-lessons").replaceChildren();
  try {
    const page = await request(`/v1/pages${state.post}`);
    if (mine !== generation) return;
    // Moved, or on sale since the catalog was read: its own address shows it.
    if (page.path !== location.pathname) history.replaceState(history.state, "", page.path + location.hash);
    if (page.kind !== "post") {
      if (!skuInURL()) await refresh();
      return skuInURL() ? reroute() : missingPost(true);
    }
    const post = await request(`/v1/posts/${encodeURIComponent(page.id)}`);
    if (mine !== generation) return;
    document.title = post.title ? `${post.title} · ${name}` : name;
    const section = sectionOf(store(), { section: post.section }, state.section);
    backTo("post-back", section);
    el("post").replaceChildren(postNode(post, { full: true, unlock }));
    el("post").querySelector("h1")?.focus({ preventScroll: true });
    // The way on is a convenience: without it the lesson is there all the same.
    if (section?.view !== "course") return;
    const lessons = await outlineOf(section.slug).catch(() => []);
    if (mine !== generation) return;
    el("post-lessons").replaceChildren(...[lessonNav(lessons, post.id)].filter(Boolean));
  } catch (error) {
    if (mine !== generation) return;
    missingPost(error.status === 404);
    if (error.status !== 404) notice(error.message, true);
  }
}
function missingPost(gone) {
  document.title = store().title;
  el("post").replaceChildren(emptyState(gone ? "search" : "alert", gone ? "Not found" : "Unavailable", homeLink()));
}
// What opens a locked post: the post itself goes in the bag, a product is read about first.
function unlock(offer) {
  if (offer.kind === "post") addToBag(offer.sku);
  else navigate(offer.path);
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
