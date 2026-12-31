// The page of a product: what shows it, what says it, and one card that buys it. The card
// asks in the order a buyer decides: which one, when or where, how many, what pays.
import { lengthLabel, timePicker } from "/booking.js";
import {
  dateLeaf,
  opensLabel,
  pictures,
  priceLine,
  progressBar,
  soldOut,
} from "/layouts.js";
import { commonOptions, mapLegend, pickable, pickedList, pickedRow, placeMap, totalOf } from "/map.js";
import { article } from "/markdown.js";
import { framed } from "/picture.js";
import { player } from "/player.js";
import { openViewer, placing, playable } from "/posts.js";
import {
  actionLabel,
  countable,
  dateParts,
  gathers,
  hasMap,
  hasOptions,
  isNightly,
  isTimed,
  kindOf,
  openLabel,
  priceTerm,
  stockLabel,
  tagline,
} from "/products.js";
import { sectionOf } from "/sections.js";
import { mapSkeleton } from "/skeleton.js";
import { seatsOf, standsMap } from "/stands.js";
import { nightsLabel, stayLabel, stayOf, stayPicker } from "/stays.js";
import {
  accessLabel,
  accessLimit,
  action,
  defaultAsset,
  el,
  emptyState,
  formatDuration,
  GIFT_LIMIT,
  icon,
  isGift,
  LINE_LIMIT,
  node,
  notice,
  paymentGroups,
  price,
  questionFields,
  request,
  saleLabel,
  unanswered,
  whenLabel,
} from "/ui.js";
import { openBag } from "/bag.js";
import { payWith } from "/pay-with.js";
import { backTo, homeLink, on, run, state, store } from "/state.js";

// What is being bought on the product page: the option picked, the product itself, or for
// one sold by places nothing until some are picked.
function chosen(product = currentProduct()) {
  if (!product) return null;
  if (hasMap(product)) return null;
  if (!hasOptions(product)) return product;
  const option =
    product.options.find((value) => value.sku === state.option) ||
    product.options.find((value) => value.renewal) ||
    product.options.find((value) => accessLimit(value).buyable) ||
    product.options[0];
  return option && { ...option, kind: product.kind, on_sale: product.on_sale, on_sale_from: product.on_sale_from };
}
// What the product asks is answered before it goes in the bag, and kept on its line.
function answersTo(product) {
  if (!product.questions?.length) return {};
  const answers = state.ask?.read() || [];
  if (unanswered(product.questions, answers)) {
    const at = product.questions.findIndex((question, index) => question.required && !answers[index]);
    state.ask?.inputs[at]?.focus();
    throw new Error("Answer the required questions first");
  }
  return { answers };
}
async function addProduct(product, count) {
  const given = answersTo(product);
  if (hasMap(product)) {
    const skus = [...state.picked];
    try {
      state.cart = await request("/v1/cart", { method: "POST", body: { skus, ...given } });
    } catch (error) {
      // Someone was quicker: the map shows what is still free.
      if (error.code === "inventory_unavailable") {
        await loadMap(product);
        throw new Error("One of these was just taken. Pick another");
      }
      throw error;
    }
    state.picked = new Set();
    renderPlaces(product);
  } else {
    const { sku } = chosen(product);
    const latest = await request("/v1/cart");
    const quantity = Math.min(
      isGift(product.kind) ? GIFT_LIMIT : LINE_LIMIT,
      (latest.items.find((item) => item.sku === sku)?.quantity || 0) + count,
    );
    state.cart = await request(`/v1/cart/${encodeURIComponent(sku)}`, {
      method: "PUT",
      body: { quantity, ...given },
    });
  }
  if (state.view) state.asset = state.view;
  state.quantity = 1;
}
// Goods stay in the bag until the buyer is done. Anything else is ready to be paid.
async function buyProduct(product, count) {
  await addProduct(product, count);
  if (gathers(product)) notice("Added to bag");
  else openBag();
}
// The photos: one in the frame, stepped with arrows, keys or swipes, and opened whole.
const gallery = { photos: [], index: 0 };
const TALLEST = 4 / 5;
const WIDEST = 2;
function showPhoto(index) {
  const { photos } = gallery;
  const title = currentProduct().title;
  gallery.index = photos.length ? (index + photos.length) % photos.length : 0;
  const media = photos[gallery.index];
  const count = photos.length > 1 ? `, photo ${gallery.index + 1} of ${photos.length}` : "";
  const frame = framed(media, "gallery-frame", { alt: `${title}${count}`, eager: true, symbol: kindOf(currentProduct()).icon });
  // The first photo gives the frame its shape, within reason.
  if (!gallery.index)
    frame.querySelector("img")?.addEventListener("load", ({ target }) => {
      const shape = Math.min(WIDEST, Math.max(TALLEST, target.naturalWidth / target.naturalHeight));
      el("product-stage").style.setProperty("--shape", String(shape));
    });
  el("product-image").replaceChildren(frame);
  el("product-image").disabled = !media;
  el("product-image").setAttribute("aria-label", `Enlarge ${title}${count}`);
  [...el("product-thumbs").children].forEach((thumb, position) =>
    thumb.setAttribute("aria-pressed", String(position === gallery.index)),
  );
}
function renderGallery(product) {
  gallery.photos = pictures(product);
  const several = gallery.photos.length > 1;
  const samples = (product.images || []).filter(playable);
  el("product-gallery").hidden = !gallery.photos.length && !samples.length && product.kind !== "goods";
  el("product-stage").hidden = !gallery.photos.length && samples.length > 0;
  el("photo-back").hidden = el("photo-next").hidden = !several;
  el("product-thumbs").replaceChildren(
    ...(several ? gallery.photos : []).map((media, index) => {
      const thumb = node("button");
      thumb.type = "button";
      thumb.setAttribute("aria-label", `Photo ${index + 1}`);
      thumb.append(framed(media, "thumb", { eager: true }));
      thumb.addEventListener("click", () => showPhoto(index));
      return thumb;
    }),
  );
  el("product-stage").style.removeProperty("--shape");
  showPhoto(0);
  // What can be heard or watched before it is bought.
  el("product-samples").hidden = !samples.length;
  el("product-samples").replaceChildren(
    ...samples.map((media) => player(media, { title: String(media.name || product.title), tag: "Sample" })),
  );
}
const stepPhoto = (by) => gallery.photos.length > 1 && showPhoto(gallery.index + by);
el("photo-back").addEventListener("click", () => stepPhoto(-1));
el("photo-next").addEventListener("click", () => stepPhoto(1));
el("product-stage").addEventListener("keydown", (event) => {
  const by = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
  if (!by) return;
  event.preventDefault();
  stepPhoto(by);
});
let swipeFrom = null;
let swiped = false;
el("product-image").addEventListener("pointerdown", (event) => {
  swipeFrom = event.clientX;
  swiped = false;
});
el("product-image").addEventListener("pointercancel", () => (swipeFrom = null));
el("product-image").addEventListener("pointerup", (event) => {
  const moved = swipeFrom === null ? 0 : event.clientX - swipeFrom;
  swipeFrom = null;
  swiped = Math.abs(moved) > 40;
  if (swiped) stepPhoto(moved < 0 ? 1 : -1);
});
el("product-image").addEventListener("click", () => {
  if (!swiped && gallery.photos.length) openViewer(gallery.photos, gallery.index);
  swiped = false;
});

// What it costs, as the merchant wrote it. For places, the exact sum of those picked.
function renderPrice(product) {
  const assets = state.catalog.assets;
  const map = hasMap(product) && state.picked.size > 0;
  if (map && state.pick) {
    const { asset } = state.pick;
    const sum = price({ asset, amount: totalOf(state.map, state.picked, asset) }, assets);
    el("product-price").replaceChildren(node("span", sum));
    // An exact amount can carry many decimals: a long one gets a smaller size.
    el("product-price").classList.toggle("long", sum.length > 12);
    return;
  }
  const offer = hasMap(product) ? product : { ...chosen(product), price_from: false };
  el("product-price").classList.remove("long");
  el("product-price").replaceChildren(priceLine(offer, assets, ""));
}
// What pays for it: one line, the other tokens and networks under it on demand.
function renderPayment(product) {
  const map = hasMap(product) ? state.map : null;
  const options = map ? commonOptions(map, state.picked) : (chosen(product) || product).payment_options;
  const groups = paymentGroups(options, state.catalog.assets);
  const entries = groups.flatMap((group) => group.options);
  const wanted = state.view || state.asset || defaultAsset(groups);
  state.pick = entries.find((option) => option.asset === wanted) || entries[0] || null;
  if (!state.pick) {
    const problem = map && state.picked.size ? "These places can't be paid for together. Buy them one by one." : "No way to pay yet";
    el("product-pay").replaceChildren(node("p", problem, "muted"));
    return;
  }
  const choose = (asset) => {
    state.view = asset;
    renderPayment(product);
    renderPrice(product);
    renderPicked(product);
    updateBuy();
  };
  el("product-pay").replaceChildren(payWith(options, state.pick.asset, choose, { key: "product", name: "product-pay" }));
}
// The ways a product is sold, side by side: a size, an edition, how long.
function renderOptions(product) {
  const several = hasOptions(product);
  el("product-options").hidden = !several;
  if (!several) return;
  const current = chosen(product);
  state.option = current.sku;
  el("options-heading").textContent = kindOf(product).pick;
  const list = node("div", null, `options${product.kind === "goods" ? " chips" : ""}`);
  list.setAttribute("role", "radiogroup");
  list.setAttribute("aria-labelledby", "options-heading");
  for (const option of product.options) {
    const row = node("label", null, "option");
    const radio = node("input");
    radio.type = "radio";
    radio.name = "product-option";
    radio.value = option.sku;
    radio.checked = option.sku === current.sku;
    radio.addEventListener("change", () => {
      state.option = option.sku;
      state.quantity = 1;
      renderPayment(product);
      renderPrice(product);
      updateBuy();
    });
    const [stock, tone] = stockLabel({ ...option, kind: product.kind });
    const gone = !accessLimit(option).buyable;
    if (gone) row.classList.add("gone");
    const text = node("span", null, "option-text");
    text.append(node("strong", option.name));
    const until = gone && option.free_at ? `Free again ${whenLabel(option.free_at.slice(0, 10))}` : "";
    if (option.available != null || option.renewal) text.append(node("small", until || stock, `stock ${tone}`));
    const cost = node("span", option.price, "option-price");
    const term = priceTerm(option.access);
    if (term) cost.append(node("small", ` ${term}`));
    row.append(radio, node("span", null, "option-mark"), text, cost);
    list.append(row);
  }
  el("options-list").replaceChildren(list);
}
// The places or times of a product sold by them. They are read each time the page is
// opened: what is free changes with every sale.
const mapBox = (product) => el(isTimed(product) ? "product-times" : "product-map");
async function loadMap(product) {
  // A place asked for by a link to it (to renew it) comes picked.
  const asked = state.option;
  const map = await request(`/v1/products/${encodeURIComponent(product.sku)}/map`);
  if (state.sku !== product.sku) return;
  state.map = map;
  // The seats picked in a block are read with it, to know they are still free.
  const wanted = (block) => [asked, ...state.picked].some((sku) => String(sku).startsWith(block.seats));
  await Promise.all(map.blocks.filter(wanted).map((block) => loadBlock(product, map, block.code)));
  if (state.sku !== product.sku) return;
  const free = new Set(map.places.filter(pickable).map((place) => place.sku));
  state.picked = new Set([...state.picked].filter((sku) => free.has(sku)));
  if (free.has(asked)) state.picked.add(asked);
  renderPlaces(product);
}
// The seats of a block, among the places of the map from then on.
async function loadBlock(product, map, code) {
  const block = map.blocks.find((value) => value.code === code);
  const { seats } = await request(`/v1/products/${encodeURIComponent(product.sku)}/map/${encodeURIComponent(code)}`);
  map.places = [...map.places.filter((place) => place.block !== code), ...seatsOf(block, seats)];
}
// As many as are bought at once: a bag holds 50 lines.
const PICKED_MOST = 30;
function renderPlaces(product) {
  const map = state.map;
  if (!map) return;
  const picking = { picked: state.picked, toggle: (sku) => togglePlace(product, sku) };
  const swap = (out, put) => pickPlaces(product, [...[...state.picked].filter((sku) => !out.includes(sku)), ...put]);
  // What is looked at (a day, a month, a block) stays when it is drawn again.
  const looking = { choose: (value) => (state.day = value) };
  state.drawn = isNightly(product)
    ? stayPicker(map, { ...picking, ...looking, month: state.day, most: PICKED_MOST, pick: (skus) => pickPlaces(product, skus) })
    : isTimed(product)
      ? timePicker(map, { ...picking, ...looking, day: state.day })
      : map.blocks.length
        ? standsMap(map, { ...picking, ...looking, swap, block: state.day, load: (code) => loadBlock(product, map, code) })
        : placeMap(map, picking);
  mapBox(product).replaceChildren(...(isTimed(product) ? [] : [mapLegend(map)]), state.drawn.element);
  renderFacts(product);
  renderPick(product);
}
const togglePlace = (product, sku) =>
  pickPlaces(product, state.picked.has(sku) ? [...state.picked].filter((value) => value !== sku) : [...state.picked, sku]);
function pickPlaces(product, skus) {
  if (skus.length > PICKED_MOST) return notice(`At most ${PICKED_MOST} at once`, true);
  state.picked = new Set(skus);
  state.drawn.update(state.picked);
  renderPick(product);
}
// What is picked, and all that follows from it.
function renderPick(product) {
  renderPayment(product);
  renderPrice(product);
  renderPicked(product);
  updateBuy();
}
function renderPicked(product) {
  const some = hasMap(product) && !!state.map && state.picked.size > 0;
  // Times are picked right above: only a map elsewhere on the page needs pointing to.
  el("product-picked").hidden = !hasMap(product) || !state.map || (isTimed(product) && !some);
  el("product-picked").replaceChildren(
    some
      ? isNightly(product)
        ? pickedStay(product)
        : pickedList(state.map, state.picked, {
          asset: state.pick?.asset,
          assets: state.catalog.assets,
          toggle: (sku) => togglePlace(product, sku),
          })
      : node("p", `${kindOf(product).choose} on the map`, "muted"),
  );
}
// The nights picked are one stay, let go of as one.
function pickedStay(product) {
  const { map, picked } = state;
  const stay = stayOf(map.places.filter((place) => picked.has(place.sku)).map((place) => place.name));
  const asset = state.pick?.asset;
  const cost = asset ? price({ asset, amount: totalOf(map, picked, asset) }, state.catalog.assets) : "";
  const list = node("ul", null, "map-picked");
  list.append(pickedRow(stayLabel(stay), nightsLabel(stay.nights), cost, () => pickPlaces(product, [])));
  return list;
}
// What its seller says of it and what it gives, as a small table.
function renderFacts(product) {
  const when = dateParts(product.date);
  const rows = [
    ...(state.map?.nights ? [["Arrival", `From ${state.map.nights.from}`], ["Leaving", `By ${state.map.nights.to}`]] : []),
    ...(isTimed(product) && state.map && !state.map.nights ? [["Each", lengthLabel(state.map.minutes)]] : []),
    ...(when ? [["Date", when.time ? `${when.long}, ${when.time}` : when.long]] : []),
    ...(product.details || []).map(({ name, value }) => [name, value]),
    ...(!product.choice && accessLabel(product.access)
      ? [["Access", product.access === "lifetime" ? "Lifetime" : formatDuration(product.access, 1)]]
      : []),
    ...(product.opens ? [["Includes", opensLabel(product)]] : []),
  ];
  el("product-facts").hidden = !rows.length;
  el("product-facts").replaceChildren(
    ...rows.map(([name, value]) => {
      const row = node("div", null, "fact");
      row.append(node("dt", name), node("dd", value));
      return row;
    }),
  );
  el("product-about").hidden = !rows.length && !product.description;
}
const currentProduct = () => state.catalog?.products.find((p) => p.sku === state.sku);
// How the page is laid out: software is presented first, a map takes the width it needs, a
// gift is one quiet column, and anything else has what buys it beside what shows it.
const layoutFor = (product) =>
  product.kind === "software" ? "hero" : product.choice === "map" ? "map" : product.kind === "donation" ? "gift" : "split";
function renderProduct() {
  const product = currentProduct();
  el("product-found").hidden = !product;
  el("product-missing").hidden = !!product;
  const name = store().title;
  if (!product) {
    el("product-missing").replaceChildren(emptyState("search", "Not found", homeLink()));
    document.title = name;
    return;
  }
  document.title = `${product.title} · ${name}`;
  const layout = layoutFor(product);
  el("product-view").dataset.kind = product.kind;
  el("product-view").dataset.layout = layout;
  backTo(sectionOf(store(), { sku: product.sku }, state.section));
  el("product-title").textContent = product.title;
  const leaf = dateLeaf(product.date);
  el("product-date").hidden = !leaf;
  el("product-date").replaceChildren(...(leaf ? [leaf] : []));
  // A hero says what it is in a line, and has a way down to its price.
  const hero = layout === "hero";
  const line = hero ? tagline(product.description, 220) : "";
  el("product-tagline").hidden = !line;
  el("product-tagline").textContent = line;
  el("product-jump").hidden = !hero || soldOut(product);
  el("product-jump-label").textContent = openLabel(product);
  el("product-jump-price").replaceChildren(priceLine(product, state.catalog.assets, ""));
  el("product-description").hidden = !product.description;
  el("product-description").replaceChildren(
    ...(product.description ? [article(product.description, placing())] : []),
  );
  renderGallery(product);
  const goal = progressBar(product);
  el("product-goal").hidden = !goal;
  el("product-goal").replaceChildren(...(goal ? [goal] : []));
  // The questions, filled in with what the bag line has (answers to a changed set are void).
  const kept = state.cart.items.find((item) => (item.parent || item.sku) === product.sku);
  state.ask = questionFields(product.questions || [], kept?.answers || []);
  el("product-asks").replaceChildren(state.ask.element);
  state.view = "";
  state.map = null;
  state.day = "";
  state.picked = new Set();
  renderOptions(product);
  renderFacts(product);
  renderPick(product);
  el("product-map").hidden = !hasMap(product) || isTimed(product);
  el("product-times").hidden = !isTimed(product);
  if (!hasMap(product)) return;
  mapBox(product).replaceChildren(mapSkeleton());
  loadMap(product).catch((error) => {
    if (state.sku !== product.sku) return;
    const again = action("Try again", () => renderProduct());
    mapBox(product).replaceChildren(emptyState("alert", error.message || "Unavailable", again));
  });
}
/** Shows the product at this address, from its beginning. */
export function openProduct() {
  state.quantity = 1;
  renderProduct();
  state.option = chosen()?.sku || "";
  el("product-title").focus({ preventScroll: true });
}
function updateBuy() {
  const product = currentProduct();
  if (!product || el("product-view").hidden) return;
  const map = hasMap(product);
  const places = state.picked.size;
  const offer = chosen(product) || product;
  const lines = state.cart.items.filter((item) => (item.parent || item.sku) === product.sku);
  const inBag = lines.reduce((sum, item) => sum + item.quantity, 0);
  const ofOffer = map ? 0 : lines.find((item) => item.sku === offer.sku)?.quantity || 0;
  const limit = accessLimit(offer, ofOffer);
  const room = map ? places : limit.max;
  const sale = saleLabel(product);
  // Before its date a product is shown, with when it goes on sale, and can't be bought.
  const closed = soldOut(product);
  const buyable =
    !state.busy && !closed && room > 0 && !!state.pick && state.catalog.status.status === "active";
  state.quantity = map ? 1 : Math.max(1, Math.min(state.quantity, room));
  const flags = [];
  const flag = (symbol, text, tone) => {
    const value = node("span", null, `pill ${tone}`.trim());
    value.append(icon(symbol), node("span", text));
    flags.push(value);
  };
  const [stock, tone] = stockLabel(product);
  if (sale) flag("clock", sale, "warning");
  else if (closed) {
    flag("alert", stock, "danger");
    if (product.free_at) flag("clock", `Free again ${whenLabel(product.free_at.slice(0, 10))}`, "warning");
  } else {
    if (limit.renewal && !map) flag("refresh", "You have it", "success");
    else if (stock && !product.campaign && !hasOptions(product)) flag(tone === "low" ? "alert" : "check", stock, tone === "low" ? "warning" : "");
    if (inBag) flag("bag", countable(offer) && !map ? `${inBag} in bag` : "In your bag", "success");
  }
  el("product-status").replaceChildren(...flags);
  el("product-buy").hidden = closed;
  el("product-questions").hidden = closed || !product.questions?.length;
  // A file, or access for good, is bought once: nothing to count, and in the bag once.
  const counted = !map && countable(offer);
  const again = !map && !counted && ofOffer > 0;
  const periods = limit.periodic;
  el("product-quantity").hidden = !counted;
  // How many is typed too. How long is only stepped: it reads as a time.
  el("qty-value").hidden = !periods;
  el("qty-input").hidden = periods;
  el("qty-input").max = String(Math.max(1, room));
  el("qty-input").disabled = !buyable;
  if (document.activeElement !== el("qty-input")) el("qty-input").value = String(state.quantity);
  el("qty-value").textContent = periods
    ? formatDuration(offer.access, state.quantity)
    : String(state.quantity);
  el("qty-value").closest(".quantity-control").setAttribute("aria-label", periods ? "Periods" : "Quantity");
  el("qty-minus").setAttribute("aria-label", periods ? "Decrease periods" : "Decrease quantity");
  el("qty-plus").setAttribute("aria-label", periods ? "Increase periods" : "Increase quantity");
  el("qty-minus").disabled = !buyable || state.quantity <= 1;
  el("qty-plus").disabled = !buyable || state.quantity >= room;
  // The total in the token picked above, exact.
  let total = "";
  try {
    const { asset, option } = state.pick;
    const cost = map
      ? totalOf(state.map, state.picked, asset)
      : (BigInt(option.amount) * BigInt(state.quantity)).toString();
    if (!map || places) total = `Total ${price({ asset, amount: cost }, state.catalog.assets)}`;
  } catch {
    /* No exact total without an exact amount. */
  }
  el("product-total").textContent = closed ? "" : total;
  el("product-pay").hidden = closed;
  const label = again
    ? "Open the bag"
    : map
      ? places
        ? `${kindOf(product).action}${places > 1 ? ` · ${places}` : ""}`
        : kindOf(product).choose
      : actionLabel({ ...offer, kind: product.kind, opens: product.opens });
  const symbol = again || gathers(product) ? "bag" : limit.renewal ? "refresh" : kindOf(product).icon;
  el("product-add").replaceChildren(icon(symbol), node("span", label));
  el("product-add").disabled = again ? state.busy : !buyable;
}
el("product-jump").addEventListener("click", () => {
  el("product-buybox").scrollIntoView({ block: "start" });
  el("product-buybox").querySelector("input, button")?.focus({ preventScroll: true });
});
el("qty-minus").addEventListener("click", () => {
  state.quantity--;
  updateBuy();
});
el("qty-plus").addEventListener("click", () => {
  state.quantity++;
  updateBuy();
});
el("qty-input").addEventListener("input", () => {
  state.quantity = Math.max(1, Math.floor(Number(el("qty-input").value)) || 1);
  updateBuy();
});
el("qty-input").addEventListener("change", () => (el("qty-input").value = String(state.quantity)));
el("product-add").addEventListener("click", () => {
  const product = currentProduct();
  if (!product) return;
  const offer = chosen(product);
  if (offer && !countable(offer) && state.cart.items.some((item) => item.sku === offer.sku)) openBag();
  else run(() => buyProduct(product, state.quantity));
});
on("busy", updateBuy);
