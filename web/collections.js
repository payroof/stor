// Posts laid out as something else than a feed: files to take, things to play, pictures on
// a wall, lessons in order. Each says what is free, and what opens the rest.
import { icon, node, safeURL } from "./ui.js";
import { contentsLabel, offers, veiled } from "./paywall.js";
import { framed, picture } from "./picture.js";
import { coverOf, fileName, formatOf, playable, previewOf, samplePlayer } from "./posts.js";

const reads = (post) => {
  const link = node("a", post.title || "Untitled");
  link.href = post.path;
  link.dataset.nav = "";
  return link;
};
const coverFrame = (post, className, symbol, href = "") =>
  (post.locked ? veiled : framed)(coverOf(post), className, { symbol, href });

/** A file or a link to take, in a row: what it is, and the button that gives it. */
export function libraryRow(post, { unlock }) {
  const row = node("article", null, `library-row${post.locked ? " locked" : ""}`);
  const body = node("div", null, "library-body");
  const title = node("h2", null, "library-title");
  title.append(reads(post));
  body.append(title);
  if (post.teaser) body.append(node("p", post.teaser, "tagline"));
  const side = node("div", null, "library-side");
  if (post.locked) {
    body.append(node("p", contentsLabel(post), "library-meta"));
    side.append(offers(post, unlock));
  } else {
    const files = (post.media || []).filter((media) => media && safeURL(media.url));
    for (const media of files.slice(0, 4)) side.append(takeLink(media));
    if (files.length > 4 || !files.length) {
      const more = reads(post);
      more.className = "button secondary";
      more.textContent = files.length ? `All ${files.length} files` : "Read";
      side.append(more);
    }
  }
  row.append(coverFrame(post, "library-cover", "file", post.path), body, side);
  return row;
}
/** The button that saves a file, or opens a page elsewhere. */
export function takeLink(media) {
  const url = safeURL(media.url);
  const elsewhere = media.type === "link";
  const link = node("a", null, "button secondary take");
  link.href = url;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  const name = media.name || fileName(url);
  if (!elsewhere) link.setAttribute("download", name);
  const label = elsewhere ? new URL(url).host.replace(/^www\./, "") : name;
  link.append(icon(elsewhere ? "external" : "download"), node("span", label, "take-name"));
  if (!elsewhere && formatOf(name)) link.append(node("small", formatOf(name), "format"));
  link.setAttribute("aria-label", elsewhere ? `Open ${label}` : `Download ${name}`);
  return link;
}

/** Something to play. Whoever may open it plays it here; everyone else hears or sees the
 *  sample, when it has one. */
export function mediaCard(post, { unlock }) {
  const sample = previewOf(post).find(playable);
  const media = post.locked ? sample : (post.media || []).find(playable) || sample;
  const video = (media?.type || (post.contains?.video ? "video" : "audio")) === "video";
  const card = node("article", null, `media-card ${video ? "video" : "audio"}${post.locked ? " locked" : ""}`);
  const body = node("div", null, "media-body");
  const title = node("h2", null, "media-title");
  title.append(reads(post));
  body.append(title);
  if (post.teaser) body.append(node("p", post.teaser, "tagline"));
  // With a cover there is something to see before a file is asked for its length.
  const play = () => samplePlayer(media, post, { preload: coverOf(post) ? "none" : "metadata" });
  if (video && media) card.append(play());
  else if (media) {
    // What can be heard is not locked: its cover is seen.
    card.append(framed(coverOf(post), "media-cover", { symbol: "music", href: post.path }));
    body.append(play());
  } else card.append(coverFrame(post, "media-cover", video ? "play" : "music", post.path));
  if (post.locked) body.append(offers(post, unlock));
  card.append(body);
  return card;
}

/** A picture that leads to its post. */
export function postTile(post) {
  const tile = node("a", null, "wall-tile");
  tile.href = post.path;
  tile.dataset.nav = "";
  const cover = coverOf(post);
  const text = node("span", null, "wall-text");
  text.append(node("strong", post.title || "Untitled"));
  // A wall takes the shape of each picture; a locked one is veiled in a frame.
  tile.append(cover && !post.locked ? picture(cover) : coverFrame(post, "wall-frame", "image"), text);
  return tile;
}

/** Lessons by chapter, in the order they are given. Those of no chapter stand by themselves
 *  where they are. */
export function chaptersOf(posts) {
  const chapters = [];
  for (const post of posts) {
    const last = chapters[chapters.length - 1];
    if (last && last.title === (post.chapter || "")) last.posts.push(post);
    else chapters.push({ title: post.chapter || "", posts: [post] });
  }
  return chapters;
}
/** What comes before and after a post, and which one it is. */
export function neighbours(posts, id) {
  const at = posts.findIndex((post) => post.id === id);
  if (at < 0) return null;
  return { before: posts[at - 1] || null, after: posts[at + 1] || null, number: at + 1, total: posts.length };
}
/** The contents of a course. */
export function outlineNode(posts) {
  const frame = node("div", null, "outline");
  let number = 0;
  for (const { title, posts: lessons } of chaptersOf(posts)) {
    const chapter = node("section", null, "chapter");
    if (title) chapter.append(node("h2", title, "chapter-title"));
    const list = node("ol", null, "lessons");
    list.start = number + 1;
    for (const post of lessons) {
      number++;
      const row = node("li");
      const link = node("a", null, `lesson${post.locked ? " locked" : ""}`);
      link.href = post.path;
      link.dataset.nav = "";
      const text = node("span", null, "lesson-text");
      text.append(node("strong", post.title || "Untitled"));
      if (post.teaser) text.append(node("span", post.teaser, "tagline"));
      const inside = contentsLabel(post);
      if (inside) text.append(node("small", inside, "muted"));
      const mark = node("span", null, "lesson-mark");
      mark.append(icon(post.locked ? "lock" : post.free ? "arrow" : "check"));
      mark.append(node("span", post.locked ? "Locked" : post.free ? "Free" : "Open"));
      link.append(node("span", String(number), "lesson-number"), coverFrame(post, "lesson-cover", "course"), text, mark);
      row.append(link);
      list.append(row);
    }
    chapter.append(list);
    frame.append(chapter);
  }
  return frame;
}
/** The way through a course, under a lesson. */
export function lessonNav(posts, id) {
  const around = neighbours(posts, id);
  if (!around || around.total < 2) return null;
  const nav = node("nav", null, "lesson-nav");
  nav.setAttribute("aria-label", "Lessons");
  const step = (post, label, symbol, className) => {
    if (!post) return node("span");
    const link = node("a", null, `lesson-step ${className}`);
    link.href = post.path;
    link.dataset.nav = "";
    const text = node("span");
    text.append(node("small", label, "muted"), node("strong", post.title || "Untitled"));
    link.append(icon(symbol), text);
    return link;
  };
  nav.append(
    step(around.before, "Before", "back", "before"),
    node("span", `${around.number} of ${around.total}`, "muted"),
    step(around.after, "Next", "arrow", "after"),
  );
  return nav;
}
