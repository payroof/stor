// Posts: text and media in any mix, laid out for reading. An open post is its Markdown with
// the files it places, then the files it doesn't. A locked one is its teaser, its sample,
// and what opens it.
import { icon, node, safeURL, setIconLabel } from "./ui.js";
import { article } from "./markdown.js";
import { paywall } from "./paywall.js";
import { framed, isImage, picture } from "./picture.js";
import { player } from "./player.js";

// Tiles a grid shows in the feed. The rest are in the viewer.
const TILES = 6;
// A longer post is cut short in the feed.
const LONG = 180;

const shown = (media) => (media && safeURL(media.url) ? media : null);

/** "Dec 27, 2026" in the reader's language. */
export function dateLabel(iso, locale) {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return new Intl.DateTimeFormat(locale, { dateStyle: "medium" }).format(date);
}
// The viewer: one image at a time over the page, stepped with arrows, keys or swipes.
export function openViewer(images, start) {
  const dialog = node("dialog", null, "viewer");
  dialog.setAttribute("aria-label", "Images");
  const stage = node("div", null, "viewer-stage");
  const caption = node("p", null, "viewer-count");
  caption.setAttribute("aria-live", "polite");
  let at = start;
  const show = (index) => {
    at = (index + images.length) % images.length;
    stage.replaceChildren(picture(images[at], { eager: true }));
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
/** Images together: `layout` as the post says, each opening the viewer. In a list `href` is
 *  the post they are of, and each leads there. */
export function gallery(images, layout, { full = false, href = "" } = {}) {
  const kind = layoutOf(layout, images.length);
  const frame = node("div", null, `images ${kind}`);
  const visible = kind === "slider" || full ? images : images.slice(0, TILES);
  frame.dataset.count = String(visible.length);
  const tiles = visible.map((media, index) => {
    const tile = node(href ? "a" : "button", null, "image-tile");
    const hidden = index === visible.length - 1 ? images.length - visible.length : 0;
    tile.setAttribute(
      "aria-label",
      `${href ? "Open the post, image" : "Open image"} ${index + 1} of ${images.length}${media.alt ? `: ${media.alt}` : ""}`,
    );
    // Tiles have a shape of their own, the other layouts take the picture's.
    tile.append(kind === "grid" ? framed(media, "image-frame", { alt: media.alt || "" }) : picture(media));
    if (hidden) tile.append(node("span", `+${hidden}`, "image-more"));
    if (href) {
      tile.href = href;
      tile.dataset.nav = "";
    } else {
      tile.type = "button";
      tile.addEventListener("click", () => openViewer(images, index));
    }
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
      behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth",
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
  if (media.type === "video") return player(media);
  const label = name || fileName(url);
  if (media.type === "audio") return player(media, { title: label });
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
/** A sample that plays, of those everyone may see, and the picture that stands for a post. */
export const playable = (media) => ["audio", "video"].includes(media?.type) && !!safeURL(media.url);
export const coverOf = (post) => previewOf(post).find(isImage) || (post.media || []).find(isImage) || null;
/** The player of a post's sample or of the whole thing, over the post's cover. */
export function samplePlayer(media, post, options = {}) {
  const video = media.type === "video";
  return player(media, {
    title: post.title || String(media.name || ""),
    poster: safeURL(coverOf(post)?.url) || "",
    tag: post.locked ? (video ? "Trailer" : "Sample") : "",
    ...options,
  });
}
/** A post, in the feed or (`full`) on its own page. `unlock` is given the offer picked. */
export function postNode(post, { full = false, unlock = () => {} } = {}) {
  // Its pictures lead to it, and on its own page they open large.
  const options = { full, href: full ? "" : post.path };
  const card = node("article", null, `post${post.locked ? " locked" : ""}${full ? " full" : ""}`);
  const head = node("header", null, "post-head");
  const date = node("a", null, "post-date");
  date.href = post.path;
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
      link.href = post.path;
      link.dataset.nav = "";
      title.append(link);
    }
    card.append(title);
  }
  if (post.locked) {
    if (post.teaser) card.append(article(post.teaser, placing()));
    card.append(...previewOf(post).filter(playable).map((media) => samplePlayer(media, post)));
    card.append(paywall(post, unlock, coverOf(post), options.href));
    return card;
  }
  const files = post.media || [];
  const place = placing(files, post.layout, options);
  if (post.body) {
    const body = article(post.body, place);
    card.append(body);
    if (!full && post.words > LONG) {
      body.classList.add("cut");
      const more = node("a", "Read on", "read-on");
      more.href = post.path;
      more.dataset.nav = "";
      more.append(icon("arrow"));
      card.append(more);
    }
  }
  card.append(...mediaNodes(files.filter((media) => !place.used.has(media)), post.layout, options));
  return card;
}
