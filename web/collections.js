// Posts laid out as something else than a feed: files to take, things to play, pictures on
// a wall, lessons in order. Each says what is free, and what opens the rest.
import { icon, node, safeURL } from "./ui.js";
import { contentsLabel, fileName, fileNode, formatOf, offerButtons, picture, postPath, previewOf } from "./posts.js";

const reads = (post) => {
  const link = node("a", post.title || "Untitled");
  link.href = postPath(post.id);
  link.dataset.nav = "";
  return link;
};
function frameOf(media, symbol, className) {
  const frame = node("span", null, className);
  frame.append(media ? picture(media) : icon(symbol));
  return frame;
}
const coverOf = (post) =>
  previewOf(post).find((media) => media.type === "image") ||
  (post.media || []).find((media) => media?.type === "image" && safeURL(media.url));
function locked(post, unlock) {
  const offers = node("div", null, "lock-offers");
  offers.append(...offerButtons(post, unlock, "Buy"));
  return offers;
}

/** A file or a link to take, in a row: what it is, and the button that gives it. */
export function libraryRow(post, { unlock }) {
  const row = node("article", null, `library-row${post.locked ? " locked" : ""}`);
  const cover = coverOf(post);
  const body = node("div", null, "library-body");
  const title = node("h2", null, "library-title");
  title.append(reads(post));
  body.append(title);
  if (post.teaser) body.append(node("p", post.teaser, "tagline"));
  const side = node("div", null, "library-side");
  if (post.locked) {
    body.append(node("p", contentsLabel(post), "library-meta"));
    side.append(locked(post, unlock));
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
  row.append(frameOf(cover, "file", "library-cover"), body, side);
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
  const playable = (media) => media && ["audio", "video"].includes(media.type) && safeURL(media.url);
  const sample = previewOf(post).find(playable);
  const media = post.locked ? sample : (post.media || []).find(playable) || sample;
  const video = (media?.type || (post.contains?.video ? "video" : "audio")) === "video";
  const cover = coverOf(post);
  const card = node("article", null, `media-card ${video ? "video" : "audio"}${post.locked ? " locked" : ""}`);
  const stage = node("div", null, "media-stage");
  if (video && media) {
    const player = fileNode(media);
    if (cover) player.poster = safeURL(cover.url);
    player.setAttribute("preload", cover ? "none" : "metadata");
    stage.append(player);
  } else stage.append(frameOf(cover, video ? "play" : "music", "media-cover"));
  const body = node("div", null, "media-body");
  const title = node("h2", null, "media-title");
  title.append(reads(post));
  body.append(title);
  if (post.teaser) body.append(node("p", post.teaser, "tagline"));
  if (post.locked && media) body.append(node("p", video ? "Trailer" : "Sample", "media-sample"));
  if (!video && media) {
    const player = node("audio");
    player.setAttribute("controls", "");
    player.setAttribute("preload", "none");
    player.setAttribute("aria-label", post.title || "Audio");
    player.src = safeURL(media.url);
    body.append(player);
  }
  if (post.locked) body.append(locked(post, unlock));
  card.append(stage, body);
  return card;
}

/** A picture that leads to its post. */
export function postTile(post) {
  const tile = node("a", null, "wall-tile");
  tile.href = postPath(post.id);
  tile.dataset.nav = "";
  const cover = coverOf(post);
  const text = node("span", null, "wall-text");
  text.append(node("strong", post.title || "Untitled"));
  if (post.locked) text.append(icon("lock"));
  tile.append(cover ? picture(cover) : frameOf(null, "image", "wall-empty"), text);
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
      link.href = postPath(post.id);
      link.dataset.nav = "";
      const text = node("span", null, "lesson-text");
      text.append(node("strong", post.title || "Untitled"));
      if (post.teaser) text.append(node("span", post.teaser, "tagline"));
      const inside = contentsLabel(post);
      if (inside) text.append(node("small", inside, "muted"));
      const mark = node("span", null, "lesson-mark");
      mark.append(icon(post.locked ? "lock" : post.free ? "arrow" : "check"));
      mark.append(node("span", post.locked ? "Locked" : post.free ? "Free" : "Open"));
      link.append(node("span", String(number), "lesson-number"), frameOf(coverOf(post), "course", "lesson-cover"), text, mark);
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
    link.href = postPath(post.id);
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
