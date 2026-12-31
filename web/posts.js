// Posts: text and media in any mix, laid out for reading. An open post is its Markdown with
// the files it places, then the files it doesn't. A locked one is its teaser, what is
// inside, and what opens it.
import { icon, node, safeURL, setIconLabel } from "./ui.js";
import { article } from "./markdown.js";
import { kindOf, priceTerm } from "./products.js";

// Tiles a grid shows in the feed. The rest are in the viewer.
const TILES = 6;
// A longer post is cut short in the feed.
const LONG = 180;
const READ_PER_MINUTE = 220;

const shown = (media) => (media && safeURL(media.url) ? media : null);
export const postPath = (id) => `/post/${encodeURIComponent(id)}`;

/** "Dec 27, 2026" in the reader's language. */
export function dateLabel(iso, locale) {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium" }).format(date);
}
/** What a post holds: "3 images · 1 video · 4 min read". */
export function contentsLabel({ contains = {}, words = 0 } = {}) {
  const named = { image: ["image", "images"], video: ["video", "videos"], audio: ["audio", "audio files"], file: ["file", "files"], link: ["link", "links"] };
  const parts = Object.entries(named)
    .filter(([kind]) => contains[kind] > 0)
    .map(([kind, [one, many]]) => `${contains[kind]} ${contains[kind] === 1 ? one : many}`);
  if (words >= READ_PER_MINUTE) parts.push(`${Math.round(words / READ_PER_MINUTE)} min read`);
  else if (words > 0) parts.push(`${words} ${words === 1 ? "word" : "words"}`);
  return parts.join(" · ");
}

export function picture(media, eager = false) {
  const image = node("img");
  image.alt = String(media.name || media.alt || "");
  image.loading = eager ? "eager" : "lazy";
  image.decoding = "async";
  image.referrerPolicy = "no-referrer";
  image.addEventListener("error", () => image.replaceWith(icon("image")));
  image.src = safeURL(media.url);
  return image;
}
// The viewer: one image at a time over the page, stepped with arrows, keys or swipes.
function openViewer(images, start) {
  const dialog = node("dialog", null, "viewer");
  dialog.setAttribute("aria-label", "Images");
  const stage = node("div", null, "viewer-stage");
  const caption = node("p", null, "viewer-count");
  caption.setAttribute("aria-live", "polite");
  let at = start;
  const show = (index) => {
    at = (index + images.length) % images.length;
    stage.replaceChildren(picture(images[at], true));
    caption.textContent = images.length > 1 ? `${at + 1} / ${images.length}` : "";
  };
  const control = (label, symbol, className, run) => {
    const button = node("button", null, `icon-button ${className}`);
    button.type = "button";
    setIconLabel(button, label, symbol);
    button.addEventListener("click", run);
    return button;
  };
  dialog.append(stage, caption, control("Close", "close", "viewer-close", () => dialog.close()));
  if (images.length > 1)
    dialog.append(
      control("Previous image", "back", "viewer-previous", () => show(at - 1)),
      control("Next image", "arrow", "viewer-next", () => show(at + 1)),
    );
  dialog.addEventListener("keydown", (event) => {
    const by = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (by && images.length > 1) show(at + by);
  });
  let from = null;
  stage.addEventListener("pointerdown", (event) => (from = event.clientX));
  stage.addEventListener("pointerup", (event) => {
    const moved = from === null ? 0 : event.clientX - from;
    from = null;
    if (Math.abs(moved) > 40 && images.length > 1) show(at + (moved < 0 ? 1 : -1));
    else if (event.target === stage) dialog.close();
  });
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  show(start);
  dialog.showModal();
}
/** How several images are laid out when the post says `auto`. */
export const layoutOf = (layout, count) => {
  if (count < 2) return "single";
  return ["grid", "slider", "masonry", "stack"].includes(layout) ? layout : "grid";
};
/** Images together: `layout` as the post says, each opening the viewer. */
export function gallery(images, layout, { full = false } = {}) {
  const kind = layoutOf(layout, images.length);
  const frame = node("div", null, `images ${kind}`);
  const visible = kind === "slider" || full ? images : images.slice(0, TILES);
  frame.dataset.count = String(visible.length);
  const tiles = visible.map((media, index) => {
    const tile = node("button", null, "image-tile");
    tile.type = "button";
    const hidden = index === visible.length - 1 ? images.length - visible.length : 0;
    tile.setAttribute(
      "aria-label",
      `Open image ${index + 1} of ${images.length}${media.alt ? `: ${media.alt}` : ""}`,
    );
    tile.append(picture(media));
    if (hidden) tile.append(node("span", `+${hidden}`, "image-more"));
    tile.addEventListener("click", () => openViewer(images, index));
    return tile;
  });
  if (kind !== "slider") {
    frame.append(...tiles);
    return frame;
  }
  const track = node("div", null, "slides");
  track.setAttribute("role", "group");
  track.setAttribute("aria-label", "Images");
  track.append(...tiles);
  const place = node("span", `1 / ${images.length}`, "slide-count");
  const current = () => Math.round(track.scrollLeft / Math.max(1, track.clientWidth));
  const step = (by) =>
    track.scrollTo({
      left: ((current() + by + images.length) % images.length) * track.clientWidth,
      behavior: "smooth",
    });
  const arrow = (label, symbol, by) => {
    const button = node("button", null, `icon-button slide-${symbol}`);
    button.type = "button";
    setIconLabel(button, label, symbol);
    button.addEventListener("click", () => step(by));
    return button;
  };
  track.addEventListener("scroll", () => (place.textContent = `${current() + 1} / ${images.length}`), {
    passive: true,
  });
  frame.append(track, arrow("Previous image", "back", -1), arrow("Next image", "arrow", 1), place);
  return frame;
}
// The last part of an address, read as a name.
export function fileName(url) {
  const last = new URL(url).pathname.split("/").pop();
  try {
    return decodeURIComponent(last);
  } catch {
    return last;
  }
}
/** What a file is by its name: "PDF", "ZIP", or "". */
export const formatOf = (name) => (/\.([a-z0-9]{1,8})$/i.exec(String(name))?.[1] || "").toUpperCase();
/** What everyone may see of a post. */
export const previewOf = (post) => (post?.preview || []).filter(shown);
/** A file that is not an image: a player, or a card that opens it. */
export function fileNode(media) {
  const url = safeURL(media.url);
  const name = String(media.name || "");
  if (media.type === "video") {
    const player = node("video", null, "video");
    player.setAttribute("controls", "");
    player.setAttribute("playsinline", "");
    player.setAttribute("preload", "metadata");
    if (name) player.setAttribute("aria-label", name);
    player.src = url;
    return player;
  }
  const label = name || fileName(url);
  if (media.type === "audio") {
    const card = node("figure", null, "file-card audio");
    const title = node("figcaption");
    title.append(icon("music"), node("span", label || "Audio"));
    const player = node("audio");
    player.setAttribute("controls", "");
    player.setAttribute("preload", "metadata");
    if (label) player.setAttribute("aria-label", label);
    player.src = url;
    card.append(title, player);
    return card;
  }
  const link = node("a", null, "file-card");
  link.href = url;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  const text = node("span", null, "file-text");
  // A PDF opens in the browser. Anything else is saved.
  const format = formatOf(label);
  const saved = media.type === "file" && format !== "PDF";
  if (media.type === "file")
    text.append(node("strong", label || "File"), node("small", saved ? `Download${format && ` · ${format}`}` : "Open the file"));
  else text.append(node("strong", new URL(url).host), node("small", url.replace(/^https?:\/\//, "")));
  link.append(icon(media.type !== "file" ? "external" : saved ? "download" : "file"), text);
  return link;
}
/** Files in the order they are listed: images that follow one another are one gallery. */
export function mediaNodes(list, layout, options) {
  const out = [];
  let images = [];
  const flush = () => {
    if (images.length) out.push(gallery(images, layout, options));
    images = [];
  };
  for (const media of list.filter(shown)) {
    if (media.type === "image") images.push(media);
    else {
      flush();
      out.push(fileNode(media));
    }
  }
  flush();
  return out;
}
/** How a text's images are shown: `files` are the ones it names by number. */
export function placing(files = [], layout = "auto", options = {}) {
  const used = new Set();
  const find = ({ to, alt }) => {
    if (/^\d+$/.test(to)) {
      const media = shown(files[to - 1]);
      if (media) used.add(media);
      return media && { alt, ...media };
    }
    const url = safeURL(to);
    return url?.startsWith("https:") ? { type: "image", url, alt } : null;
  };
  const gone = () => node("span", "File not available", "muted");
  return {
    used,
    image: (to, alt) => {
      const media = find({ to, alt });
      return media?.type === "image" ? picture(media) : media ? fileNode(media) : gone();
    },
    images: (list) => {
      const nodes = mediaNodes(list.map(find).filter(Boolean), layout, options);
      if (!nodes.length) return gone();
      const frame = node("div", null, "placed");
      frame.append(...nodes);
      return frame;
    },
  };
}
/** What opens a locked post: a button for each offer. */
export const offerButtons = (post, unlock, own = "Buy this post") =>
  (post.unlock || []).map((offer) => {
    const button = node("button", null, offer.kind === "post" ? "button" : "button secondary");
    button.type = "button";
    const cost = [offer.price, offer.kind === "post" ? "" : priceTerm(offer.access)].filter(Boolean).join(" ");
    button.append(
      icon(kindOf(offer).icon),
      node("span", offer.kind === "post" ? own : offer.title),
      node("strong", cost),
    );
    button.addEventListener("click", () => unlock(offer));
    return button;
  });
function lock(post, unlock) {
  const panel = node("div", null, "lock");
  const head = node("div", null, "lock-head");
  const text = node("div");
  const inside = contentsLabel(post);
  text.append(node("strong", lockLabel(post)), node("p", inside, "muted"));
  head.append(icon("lock"), text);
  const offers = node("div", null, "lock-offers");
  offers.append(...offerButtons(post, unlock));
  panel.append(head, offers);
  return panel;
}
/** Whom a locked post is for. */
export function lockLabel({ unlock = [] } = {}) {
  const kinds = new Set(unlock.map((offer) => offer.kind));
  if (kinds.size === 1 && kinds.has("post")) return "Paid post";
  return kinds.has("subscription") ? "For subscribers" : "For customers";
}
/** A post, in the feed or (`full`) on its own page. `unlock` is given the offer picked. */
export function postNode(post, { full = false, unlock = () => {} } = {}) {
  const card = node("article", null, `post${post.locked ? " locked" : ""}${full ? " full" : ""}`);
  const head = node("header", null, "post-head");
  const date = node("a", null, "post-date");
  date.href = postPath(post.id);
  date.dataset.nav = "";
  const time = node("time", dateLabel(post.published_at));
  time.setAttribute("datetime", post.published_at);
  date.append(time);
  head.append(date);
  if (!post.free) {
    const mark = node("span", null, "post-mark");
    mark.append(icon(post.locked ? "lock" : "check"), node("span", post.locked ? "Locked" : "Unlocked"));
    head.append(mark);
  }
  card.append(head);
  if (post.title) {
    const title = node(full ? "h1" : "h2", null, "post-title");
    if (full) {
      title.textContent = post.title;
      title.tabIndex = -1;
    } else {
      const link = node("a", post.title);
      link.href = postPath(post.id);
      link.dataset.nav = "";
      title.append(link);
    }
    card.append(title);
  }
  if (post.locked) {
    if (post.teaser) card.append(article(post.teaser, placing()));
    card.append(...mediaNodes(previewOf(post), "auto", { full }));
    card.append(lock(post, unlock));
    return card;
  }
  const files = post.media || [];
  const place = placing(files, post.layout, { full });
  if (post.body) {
    const body = article(post.body, place);
    card.append(body);
    if (!full && post.words > LONG) {
      body.classList.add("cut");
      const more = node("a", "Read on", "read-on");
      more.href = postPath(post.id);
      more.dataset.nav = "";
      more.append(icon("arrow"));
      card.append(more);
    }
  }
  card.append(...mediaNodes(files.filter((media) => !place.used.has(media)), post.layout, { full }));
  return card;
}
