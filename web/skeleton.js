// What a page looks like while it is on its way: its shape in quiet blocks, in the colours
// of the theme. Each says once, to those who can't see it, that it is loading.
import { node } from "./ui.js";

const bone = (className = "") => node("span", null, `bone ${className}`.trim());
const group = (className, ...children) => {
  const value = node("div", null, className);
  value.append(...children);
  return value;
};
const times = (count, make) => Array.from({ length: count }, (_, index) => make(index));
function waiting(className, ...children) {
  const value = group(`skeleton ${className}`, ...children);
  value.setAttribute("role", "status");
  value.setAttribute("aria-label", "Loading");
  return value;
}
const lines = (count) => times(count, (index) => bone(index === count - 1 ? "line short" : "line"));

const card = () => group("bone-card", bone("cover"), group("bone-body", bone("title"), bone("line short")));
/** The shop: a bar of tools over a grid of cards. */
export const shopSkeleton = () =>
  waiting(
    "bone-shop",
    group("bone-tools", ...times(4, () => bone("chip"))),
    group("product-grid", ...times(8, card)),
  );
/** One product: what it looks like on the left, what buys it on the right. */
export const productSkeleton = () =>
  waiting(
    "bone-product",
    group("bone-main", bone("picture"), ...lines(4)),
    group("bone-side", bone("heading"), bone("line short"), bone("panel"), bone("action")),
  );
/** Posts, each a few lines and a picture. */
export const postsSkeleton = (count = 3) =>
  waiting(
    "posts",
    ...times(count, (index) =>
      group("post", bone("line tiny"), bone("title"), ...lines(3), ...(index % 2 ? [] : [bone("picture")])),
    ),
  );
/** Rows of a list: orders, what a key holds. */
export const rowsSkeleton = (count = 4) =>
  waiting("bone-rows", ...times(count, () => group("bone-row", bone("dot"), group("bone-body", bone("line"), bone("line short")))));
/** An order: its steps, then what is to be paid. */
export const orderSkeleton = () =>
  waiting(
    "bone-order",
    bone("heading"),
    group("bone-steps", ...times(4, () => bone("dot"))),
    bone("panel"),
    ...times(2, () => bone("line")),
  );
/** A grid of places. */
export const mapSkeleton = () => waiting("bone-map", ...times(48, () => bone("seat")));
/** The skeleton of the page at this address. */
export function pageSkeleton({ pathname = "/", hash = "" } = {}) {
  if (hash.startsWith("#order/")) return orderSkeleton();
  if (pathname.startsWith("/p/")) return productSkeleton();
  if (pathname.startsWith("/post/")) return postsSkeleton(1);
  return pathname === "/posts" ? postsSkeleton() : shopSkeleton();
}
