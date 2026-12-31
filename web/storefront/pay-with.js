// What pays, in one line: the token and its network. The others open under it on demand, so
// a store with many tokens never pushes what is bought out of view.
import { node, paymentGroups, paymentPicker, tokenTone } from "/ui.js";
import { state } from "/state.js";

/** `key` names the choice: whether it is open outlives a redraw. `assets` describe the tokens:
 *  the store's as they are now, unless told. */
export function payWith(options, asset, choose, { key, name, assets = state.catalog?.assets }) {
  const groups = paymentGroups(options, assets);
  const chosen = groups.flatMap((group) => group.options).find((option) => option.asset === asset);
  const symbol = groups.find((group) => group.options.includes(chosen))?.symbol || "";
  const several = options.length > 1;
  const current = node("span", null, "pay-with-current");
  const dot = node("span", null, "badge token");
  dot.dataset.tone = tokenTone(symbol);
  dot.setAttribute("aria-hidden", "true");
  current.append(dot, node("strong", symbol));
  if (chosen?.network) current.append(node("span", `on ${chosen.network}`, "muted"));
  if (!several) {
    const line = node("div", null, "pay-with pay-with-summary");
    line.append(node("span", "Pay with", "caption muted"), current);
    return line;
  }
  const frame = node("details", null, "pay-with");
  frame.open = !!state.payOpen[key];
  frame.addEventListener("toggle", () => (state.payOpen[key] = frame.open));
  const summary = node("summary", null, "pay-with-summary");
  summary.append(node("span", "Pay with", "caption muted"), current, node("span", "Change", "pay-with-change"));
  frame.append(summary, paymentPicker(groups, asset, choose, { name, disabled: state.busy }));
  return frame;
}
