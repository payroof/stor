// Merchants' pictures. They load from their host without a referrer. Whatever shape a
// picture and its frame have, it is shown whole: what is left of the frame is filled with
// the picture itself, blurred.
import { icon, node, safeURL } from "./ui.js";

// A shape this close to the frame's fills it: what is cut off can't be noticed.
const CLOSE = 0.03;

export const isImage = (media) => media?.type === "image" && !!safeURL(media.url);

/** An image. While it is on its way its place is a skeleton; a broken one is an icon. */
export function picture(media, { alt = String(media.name || media.alt || ""), eager = false, symbol = "image" } = {}) {
  const image = node("img", null, "coming");
  image.alt = alt;
  image.loading = eager ? "eager" : "lazy";
  image.decoding = "async";
  image.referrerPolicy = "no-referrer";
  image.addEventListener("load", () => image.classList.remove("coming"));
  image.addEventListener("error", () => image.replaceWith(icon(symbol)));
  image.src = safeURL(media.url);
  return image;
}
/** How a picture sits in a frame: `fits` when their shapes are close, else `whole`. */
export function fitOf(image, frame) {
  const ratio = (image.width / image.height) / (frame.width / frame.height);
  return Math.abs(ratio - 1) <= CLOSE ? "fits" : "whole";
}
/** A frame of the shape `className` gives it with the whole picture in it, or with an icon
 *  when there is no picture. With `href` it leads there, for a pointer: the title beside it
 *  is the same link for everyone else. */
export function framed(media, className, { alt = "", eager = false, symbol = "image", href = "" } = {}) {
  const frame = node(href ? "a" : "span", null, `frame ${className}`);
  if (href) {
    frame.href = href;
    frame.dataset.nav = "";
    frame.tabIndex = -1;
    frame.setAttribute("aria-hidden", "true");
  }
  if (!isImage(media)) {
    frame.append(icon(symbol));
    return frame;
  }
  const image = picture(media, { alt, eager, symbol });
  image.addEventListener("load", () => {
    // Measured after whoever shapes the frame by its picture.
    requestAnimationFrame(() => fillFrame(frame, image));
  });
  frame.append(image);
  return frame;
}
function fillFrame(frame, image) {
  const fit = fitOf(
    { width: image.naturalWidth, height: image.naturalHeight },
    { width: frame.clientWidth, height: frame.clientHeight },
  );
  frame.classList.add(fit);
  if (fit === "fits") return;
  const fill = node("img", null, "frame-fill");
  fill.alt = "";
  fill.referrerPolicy = "no-referrer";
  fill.src = image.src;
  frame.prepend(fill);
}
