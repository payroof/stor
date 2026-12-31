// What stands in the place of a post that isn't open to the reader: its cover blurred (the
// server never sends what is behind), what is inside, and what opens it.
import { icon, node } from "./ui.js";
import { framed, isImage } from "./picture.js";
import { kindOf, priceTerm } from "./products.js";

const READ_PER_MINUTE = 220;
const named = {
  image: ["image", "images"],
  video: ["video", "videos"],
  audio: ["recording", "recordings"],
  file: ["file", "files"],
  link: ["link", "links"],
};
const symbols = { image: "image", video: "play", audio: "music", file: "file", link: "link" };

/** What a post holds, each part with its icon: "3 images", "1 video", "4 min read". */
export function partsOf({ contains = {}, words = 0 } = {}) {
  const parts = Object.entries(named)
    .filter(([kind]) => contains[kind] > 0)
    .map(([kind, [one, many]]) => [symbols[kind], `${contains[kind]} ${contains[kind] === 1 ? one : many}`]);
  if (words >= READ_PER_MINUTE) parts.push(["post", `${Math.round(words / READ_PER_MINUTE)} min read`]);
  else if (words > 0) parts.push(["post", `${words} ${words === 1 ? "word" : "words"}`]);
  return parts;
}
/** The same in a line. */
export const contentsLabel = (post) => partsOf(post).map(([, label]) => label).join(" · ");
/** Whom a locked post is for. */
export function lockLabel({ unlock = [] } = {}) {
  const kinds = new Set(unlock.map((offer) => offer.kind));
  if (kinds.has("post")) return "Paid post";
  return kinds.has("subscription") ? "For members" : "For customers";
}
/** What opens a locked post, the post itself first: that is one payment for what the reader
 *  came for. `unlock` is given the offer picked. */
export function offers(post, unlock) {
  const frame = node("div", null, "unlock");
  const list = [...(post.unlock || [])].sort((a, b) => (b.kind === "post") - (a.kind === "post"));
  frame.append(
    ...list.map((offer, index) => {
      const itself = offer.kind === "post";
      const button = node("button", null, index ? "button secondary" : "button");
      button.type = "button";
      const cost = [offer.price, itself ? "" : priceTerm(offer.access)].filter(Boolean).join(" ");
      button.append(icon(itself ? "lock" : kindOf(offer).icon), node("span", itself ? "Unlock" : offer.title), node("strong", cost));
      button.addEventListener("click", () => unlock(offer));
      return button;
    }),
  );
  return frame;
}
/** A cover that says it is locked, for a list. */
export function veiled(cover, className, options) {
  const frame = framed(cover, `${className} veiled`, options);
  const mark = node("span", null, "veil-lock");
  mark.append(icon("lock"));
  frame.append(mark);
  return frame;
}
/** The whole of it, where the post would be. Without a cover there are lines of a text. With
 *  `href` what is behind leads there. */
export function paywall(post, unlock, cover = null, href = "") {
  const frame = node("section", null, "paywall");
  frame.setAttribute("aria-label", lockLabel(post));
  const behind = node("div", null, "paywall-behind");
  behind.setAttribute("aria-hidden", "true");
  if (isImage(cover)) behind.append(framed(cover, "paywall-cover", { href }));
  else behind.append(...Array.from({ length: 9 }, () => node("i")));
  const panel = node("div", null, "paywall-panel");
  const mark = node("span", null, "paywall-lock");
  mark.append(icon("lock"));
  const inside = node("ul", null, "paywall-parts");
  inside.append(
    ...partsOf(post).map(([symbol, label]) => {
      const part = node("li");
      part.append(icon(symbol), node("span", label));
      return part;
    }),
  );
  panel.append(mark, node("strong", lockLabel(post), "paywall-title"), inside, offers(post, unlock));
  if (post.unlock?.length) panel.append(node("p", "Opens as soon as the payment confirms. No account needed.", "caption"));
  frame.append(behind, panel);
  return frame;
}
