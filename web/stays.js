// Nights to stay: the day of arrival is picked, then the day of leaving. Each night is a
// place like any other (see map.js), named by the day it begins: "2027-01-15".
import { dayParts } from "./booking.js";
import { pickable } from "./map.js";
import { icon, node, setIconLabel } from "./ui.js";

const DAY = 86_400_000;
const WEEKS = 6;
const dayOf = (time) => new Date(time).toISOString().slice(0, 10);
/** The day `by` days after another. */
export const dayAfter = (day, by = 1) => dayOf(Date.parse(`${day}T00:00:00Z`) + by * DAY);
/** The nights from a day of arrival to one of leaving, or null when one of them is taken or
 *  there is none. `free` holds the nights that can be had. */
export function nightsBetween(free, arrival, leaving) {
  if (!(arrival < leaving)) return null;
  const nights = [];
  for (let day = arrival; day < leaving; day = dayAfter(day)) {
    if (!free.has(day)) return null;
    nights.push(day);
  }
  return nights;
}
/** The nights as one stay: when it begins and ends, and how long it is. */
export function stayOf(nights) {
  const sorted = [...nights].sort();
  if (!sorted.length) return null;
  return { arrival: sorted[0], leaving: dayAfter(sorted[sorted.length - 1]), nights: sorted.length };
}
export const nightsLabel = (count) => `${count} ${count === 1 ? "night" : "nights"}`;
/** "Fri, Jan 15 – Mon, Jan 18". */
export const stayLabel = ({ arrival, leaving }, locale) => `${dayParts(arrival, locale).short} – ${dayParts(leaving, locale).short}`;
/** The days of a month in whole weeks from Monday, always as many, with "" outside it. */
export function monthDays(month) {
  const first = Date.parse(`${month}-01T00:00:00Z`);
  const before = (new Date(first).getUTCDay() + 6) % 7;
  return Array.from({ length: WEEKS * 7 }, (_, at) => {
    const day = dayOf(first + (at - before) * DAY);
    return day.startsWith(month) ? day : "";
  });
}
const monthAfter = (month, by) => {
  const [year, number] = month.split("-").map(Number);
  return dayOf(Date.UTC(year, number - 1 + by, 1)).slice(0, 7);
};

/** A month of days. `pick(skus)` is given the nights of the stay whenever it changes, at most
 *  `most`. Returns the element and `update(picked)`, which shows what is picked. */
export function stayPicker(map, { picked, pick, most, month = "", choose = () => {} }) {
  const sku = new Map(map.places.map((place) => [place.name, place.sku]));
  const nameOf = new Map(map.places.map((place) => [place.sku, place.name]));
  const free = new Set(map.places.filter(pickable).map((place) => place.name));
  const known = [...sku.keys()].sort();
  const [first, last] = [known[0].slice(0, 7), dayAfter(known[known.length - 1]).slice(0, 7)];
  let stay = null;
  // Arrived, and yet to say when they leave.
  let leaving = false;
  let shown = month >= first && month <= last ? month : ([...free].sort()[0] || known[0]).slice(0, 7);

  const frame = node("div", null, "stay");
  const head = node("div", null, "stay-head");
  const turn = (label, symbol, by) => {
    const button = node("button", null, "icon-button");
    button.type = "button";
    setIconLabel(button, label, symbol);
    button.addEventListener("click", () => {
      shown = monthAfter(shown, by);
      choose(shown);
      draw();
    });
    return button;
  };
  const [before, after] = [turn("Previous month", "back", -1), turn("Next month", "arrow", 1)];
  const title = node("p", null, "stay-month");
  title.setAttribute("aria-live", "polite");
  head.append(before, title, after);
  const week = node("div", null, "stay-week");
  week.setAttribute("aria-hidden", "true");
  // Any Monday, and the days after it.
  for (let i = 0; i < 7; i++) week.append(node("span", dayParts(dayAfter("2024-01-01", i)).weekday));
  const grid = node("div", null, "stay-days");
  grid.setAttribute("role", "group");
  const said = node("p", null, "stay-said");
  said.setAttribute("role", "status");
  const note = node("p", null, "times-note muted");
  note.append(
    icon("clock"),
    node("span", `Arrive from ${map.nights.from}, leave by ${map.nights.to}, by the clock in ${map.zone.replace(/_/g, " ")}`),
  );
  frame.append(head, week, grid, said, note);

  function press(day) {
    const nights = leaving && stay ? nightsBetween(free, stay.arrival, day) : null;
    if (nights && nights.length <= most) {
      leaving = false;
      pick(nights.map((night) => sku.get(night)));
    } else if (free.has(day)) {
      leaving = true;
      pick([sku.get(day)]);
    }
  }
  function draw(focus = "") {
    title.textContent = new Intl.DateTimeFormat(undefined, { timeZone: "UTC", month: "long", year: "numeric" }).format(
      new Date(`${shown}-01T00:00:00Z`),
    );
    grid.setAttribute("aria-label", title.textContent);
    before.disabled = shown <= first;
    after.disabled = shown >= last;
    grid.replaceChildren(
      ...monthDays(shown).map((day) => {
        if (!day) return node("span");
        const button = node("button", String(Number(day.slice(8))), "stay-day");
        button.type = "button";
        button.dataset.day = day;
        const until = leaving && stay ? nightsBetween(free, stay.arrival, day) : null;
        // A taken night can still be the morning someone leaves.
        const open = free.has(day) || (!!until && until.length <= most);
        button.disabled = !open;
        const role = !stay ? "" : day === stay.arrival ? "arrival" : day === stay.leaving ? "leaving" : day > stay.arrival && day < stay.leaving ? "between" : "";
        if (role) button.classList.add(role);
        button.setAttribute("aria-pressed", String(!!role));
        button.setAttribute(
          "aria-label",
          [dayParts(day).long, role === "arrival" ? "arrival" : role === "leaving" ? "leaving" : "", open ? "" : "taken"].filter(Boolean).join(", "),
        );
        button.addEventListener("click", () => {
          press(day);
          grid.querySelector(`[data-day="${day}"]`)?.focus();
        });
        return button;
      }),
    );
    if (focus) grid.querySelector(`[data-day="${focus}"]`)?.focus();
    said.textContent = !stay
      ? "Pick the day you arrive"
      : `${stayLabel(stay)} · ${nightsLabel(stay.nights)}${leaving ? ". Pick the day you leave" : ""}`;
  }
  const update = (chosen) => {
    stay = stayOf([...chosen].map((value) => nameOf.get(value)).filter(Boolean));
    if (!stay) leaving = false;
    draw();
  };
  update(picked);
  return { element: frame, update };
}
