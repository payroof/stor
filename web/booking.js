// Times to book: a day is picked first, then hours of it. Each time is a place like any
// other (see map.js), named by the clock there: "2027-01-15 14:00".
import { icon, node } from "./ui.js";
import { pickable } from "./map.js";

/** The day and hour of a time's name, or null. */
export function clockOf(name) {
  const match = /^(\d{4}-\d{2}-\d{2}) (\d{2}):(\d{2})$/.exec(String(name));
  return match && { day: match[1], minute: Number(match[2]) * 60 + Number(match[3]) };
}
const two = (value) => String(value).padStart(2, "0");
export const hourLabel = (minute) => `${two(Math.floor(minute / 60) % 24)}:${two(minute % 60)}`;
/** A day as its parts in the reader's language. No time zone is applied: it is the day there. */
export function dayParts(day, locale) {
  const date = new Date(`${day}T00:00:00Z`);
  const part = (options) => new Intl.DateTimeFormat(locale, { timeZone: "UTC", ...options }).format(date);
  return {
    weekday: part({ weekday: "short" }),
    day: String(date.getUTCDate()),
    month: part({ month: "short" }),
    long: part({ weekday: "long", day: "numeric", month: "long" }),
    short: part({ weekday: "short", day: "numeric", month: "short" }),
  };
}
/** "Fri, Jan 15 · 14:00–15:00". */
export function timeLabel(name, minutes, locale) {
  const at = clockOf(name);
  if (!at) return String(name);
  return `${dayParts(at.day, locale).short} · ${hourLabel(at.minute)}–${hourLabel(at.minute + minutes)}`;
}
/** "1 hour", "45 min", "1 hour 30 min". */
export function lengthLabel(minutes) {
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return [hours && `${hours} ${hours === 1 ? "hour" : "hours"}`, rest && `${rest} min`].filter(Boolean).join(" ");
}
/** The times by day, both in order. */
export function byDay(places) {
  const days = new Map();
  for (const place of places) {
    const day = clockOf(place.name)?.day;
    if (day) days.set(day, [...(days.get(day) || []), place]);
  }
  return days;
}
/** A strip of days over the times of the one picked. `toggle(sku)` is called for a time
 *  picked or let go. Returns the element and `update(picked)`, which shows what is picked. */
export function timePicker(map, { picked, toggle, day = "", choose = () => {} }) {
  const days = byDay(map.places);
  const free = (list) => list.filter(pickable).length;
  let current = days.has(day) ? day : [...days].find(([, list]) => free(list))?.[0] || [...days.keys()][0];
  let chosen = new Set(picked);
  const frame = node("div", null, "times");
  const strip = node("div", null, "days");
  strip.setAttribute("role", "group");
  strip.setAttribute("aria-label", "Day");
  const title = node("p", null, "times-day");
  title.setAttribute("aria-live", "polite");
  const list = node("div", null, "hours");
  list.setAttribute("role", "group");
  const tabs = new Map();
  let buttons = new Map();
  const update = (next) => {
    chosen = new Set(next);
    for (const [sku, button] of buttons) button.setAttribute("aria-pressed", String(chosen.has(sku)));
    for (const [name, tab] of tabs)
      tab.classList.toggle("has-picked", days.get(name).some((place) => chosen.has(place.sku)));
  };
  const show = (name) => {
    current = name;
    choose(name);
    for (const [key, tab] of tabs) tab.setAttribute("aria-pressed", String(key === name));
    title.textContent = dayParts(name).long;
    list.setAttribute("aria-label", title.textContent);
    buttons = new Map();
    list.replaceChildren(
      ...days.get(name).map((place) => {
        const { minute } = clockOf(place.name);
        const open = pickable(place);
        const button = node("button", hourLabel(minute), "hour");
        button.type = "button";
        button.disabled = !open;
        const until = hourLabel(minute + map.minutes);
        button.setAttribute("aria-label", `${hourLabel(minute)} to ${until}${!open ? ", taken" : place.available > 1 ? `, ${place.available} left` : ""}`);
        if (open && place.available > 1) button.append(node("small", `${place.available} left`));
        button.addEventListener("click", () => toggle(place.sku));
        buttons.set(place.sku, button);
        return button;
      }),
    );
    update(chosen);
  };
  for (const [name, places] of days) {
    const parts = dayParts(name);
    const tab = node("button", null, "day");
    tab.type = "button";
    const left = free(places);
    tab.append(node("small", parts.weekday), node("strong", parts.day), node("small", parts.month));
    tab.setAttribute("aria-label", `${parts.long}, ${left ? `${left} free` : "fully booked"}`);
    if (!left) tab.classList.add("full");
    tab.addEventListener("click", () => show(name));
    tabs.set(name, tab);
    strip.append(tab);
  }
  const note = node("p", null, "times-note muted");
  note.append(icon("clock"), node("span", `${lengthLabel(map.minutes)} each, by the clock in ${map.zone.replace(/_/g, " ")}`));
  frame.append(strip, title, list, note);
  show(current);
  return { element: frame, update };
}
