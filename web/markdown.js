// Markdown as a merchant writes it in a sheet's cell, built as DOM nodes: headings, lists,
// quotes, tables, code, links, images, and a few inline HTML tags. Every word of theirs
// becomes text and every address is checked, so nothing written there can run in the page.
import { linkify, node, safeURL } from "./ui.js";

// What may be written as HTML: inline tags with no attributes, and <details>.
const TAGS = new Set(["b", "strong", "i", "em", "u", "s", "del", "mark", "sub", "sup", "small", "kbd"]);
// How deep quotes, lists and emphasis may nest: enough for any text, and an end to the work.
const DEPTH = 8;
// The longest text of a link.
const LABEL = 1000;
// A page of this store: the front page, a section, or a product or post in one. They open in
// place. What begins with one of Stor's own words is no page (see `RESERVED` in sections.rs).
const PAGE =
  /^\/(?!(?:healthz|readyz|v1|media)(?:\/|$))(?:[a-z0-9](?:[a-z0-9-]{0,38}[a-z0-9])?(?:\/(?!\.{1,2}$)[A-Za-z0-9._~-]{1,64})?)?$/;

// Where a link may lead: another site, a mail address, or a page of this store.
export function linkTarget(raw) {
  const value = String(raw ?? "").trim();
  if (PAGE.test(value)) return { href: value, here: true };
  if (/^mailto:[^\s@]+@[^\s@]+$/i.test(value)) return { href: value };
  const href = safeURL(value);
  return href ? { href } : null;
}
function anchor(target, children) {
  const link = node("a");
  link.href = target.href;
  if (target.here) link.dataset.nav = "";
  else if (!target.href.toLowerCase().startsWith("mailto:")) {
    link.target = "_blank";
    link.rel = "noopener noreferrer";
  }
  link.append(...children);
  return link;
}
// Plain text, its line breaks and bare https:// links kept.
export function plain(text, links = true) {
  return (links ? linkify(text) : [{ text }]).flatMap((part) => {
    if (part.href) return [anchor({ href: part.href }, [part.text])];
    return part.text.split("\n").flatMap((line, index) => (index ? [node("br"), line] : [line]));
  });
}
// The `]` that closes the `[` before `from`, or -1.
function closing(text, from) {
  let open = 1;
  for (let at = from; at < Math.min(text.length, from + LABEL); at++) {
    if (text[at] === "\\") at++;
    else if (text[at] === "[") open++;
    else if (text[at] === "]" && !--open) return at;
  }
  return -1;
}
const DESTINATION = /\(\s*<?([^\s()<>]*(?:\([^\s()<>]*\)[^\s()<>]*)*)>?(?:\s+(?:"[^"\n]*"|'[^'\n]*'))?\s*\)/y;
// The address in parentheses at `at`: `(https://… "title")`.
function destination(text, at) {
  DESTINATION.lastIndex = at;
  const match = DESTINATION.exec(text);
  return match && { to: match[1], end: DESTINATION.lastIndex };
}
const MARKS = [
  ["**", "strong"],
  ["__", "strong"],
  ["~~", "s"],
  ["*", "em"],
  ["_", "em"],
];
const word = (char) => /[\p{L}\p{N}]/u.test(char || "");
// Where the mark opened just before `from` closes, or -1.
function closer(text, mark, from) {
  for (let at = text.indexOf(mark, from); at >= 0; at = text.indexOf(mark, at + 1)) {
    if (at === from || /\s/.test(text[at - 1]) || text[at - 1] === "\\") continue;
    // `**` inside `*…*` is another mark, and `_` inside a word is a letter of it.
    if (mark.length === 1 && (text[at + 1] === mark || text[at - 1] === mark)) continue;
    if (mark[0] === "_" && word(text[at + mark.length])) continue;
    // `***both***`: the outer mark closes last.
    while (mark.length === 2 && text[at + 2] === mark[0]) at++;
    return at;
  }
  return -1;
}
/** The nodes of one line or paragraph. `image(to, alt)` shows an image, or returns null. */
export function inline(text, image = () => null, depth = 0, links = true) {
  const out = [];
  if (depth > DEPTH) return [text];
  // What had no end once has none further on either: not looked for again.
  const endless = new Set();
  let held = "";
  let at = 0;
  const flush = () => {
    if (held) out.push(...plain(held, links));
    held = "";
  };
  const put = (value, end) => {
    flush();
    out.push(value);
    at = end;
  };
  // The text of a link holds no other link.
  const inside = (from, to, linked = links) => inline(text.slice(from, to), image, depth + 1, linked);
  scan: while (at < text.length) {
    const char = text[at];
    if (char === "\\" && /[!-/:-@[-`{-~]/.test(text[at + 1] || "")) {
      // An escaped character is itself, and never part of a link or a mark.
      put(text[at + 1], at + 2);
      continue;
    }
    if (char === "`") {
      const ticks = /^`+/.exec(text.slice(at))[0];
      const end = endless.has(ticks) ? -1 : text.indexOf(ticks, at + ticks.length);
      if (end > 0) {
        put(node("code", text.slice(at + ticks.length, end).trim()), end + ticks.length);
        continue;
      }
      endless.add(ticks);
      held += ticks;
      at += ticks.length;
      continue;
    }
    if (char === "[" || (char === "!" && text[at + 1] === "[")) {
      const start = char === "!" ? at + 2 : at + 1;
      const end = closing(text, start);
      const to = end > 0 && destination(text, end + 1);
      if (to && char === "!") {
        const shown = image(to.to, text.slice(start, end));
        if (shown) {
          put(shown, to.end);
          continue;
        }
      } else if (to) {
        const target = links && linkTarget(to.to);
        if (target) {
          put(anchor(target, inside(start, end, false)), to.end);
          continue;
        }
      }
    }
    if (char === "<") {
      const tag = /^<(\/?)([a-z]{1,7})\s*(\/?)>/i.exec(text.slice(at, at + 12));
      const name = tag?.[2].toLowerCase();
      if (name === "br") {
        put(node("br"), at + tag[0].length);
        continue;
      }
      if (tag && !tag[1] && TAGS.has(name) && !endless.has(`<${name}`)) {
        const from = at + tag[0].length;
        const end = text.slice(from).search(new RegExp(`</${name}\\s*>`, "i"));
        if (end >= 0) {
          const value = node(name);
          value.append(...inside(from, from + end));
          put(value, text.indexOf(">", from + end) + 1);
          continue;
        }
        endless.add(`<${name}`);
      }
      const link = /^<(https?:\/\/[^\s<>]+|mailto:[^\s<>]+)>/i.exec(text.slice(at, at + 2100));
      const target = links && link && linkTarget(link[1]);
      if (target) {
        put(anchor(target, [link[1]]), at + link[0].length);
        continue;
      }
    }
    // An address is taken whole, so an underscore in it is no emphasis.
    if (char === "h" && text.startsWith("https://", at)) {
      const address = /^\S+/.exec(text.slice(at))[0];
      held += address;
      at += address.length;
      continue;
    }
    for (const [mark, tag] of MARKS) {
      if (char !== mark[0] || !text.startsWith(mark, at)) continue;
      const from = at + mark.length;
      if (endless.has(mark) || /^\s|^$/.test(text[from] || "")) continue;
      if (mark[0] === "_" && word(text[at - 1])) continue;
      const end = closer(text, mark, from);
      if (end < 0) {
        endless.add(mark);
        continue;
      }
      const value = node(tag);
      value.append(...inside(from, end));
      put(value, end + mark.length);
      continue scan;
    }
    held += char;
    at++;
  }
  flush();
  return out;
}

const FENCE = /^ {0,3}(`{3,}|~{3,})(.*)$/;
const HEADING = /^ {0,3}(#{1,6})\s+(.+?)\s*#*$/;
const RULE = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
const QUOTE = /^ {0,3}>\s?/;
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const DIVIDER = /^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$/;
const DETAILS = /^\s*<details>\s*(?:<summary>(.*?)<\/summary>)?\s*(.*)$/i;
const IMAGES = /^\s*(?:!\[[^\]\n]*\]\([^\s()]+(?:\s+"[^"\n]*")?\)\s*)+$/;
const EACH_IMAGE = /!\[([^\]\n]*)\]\(([^\s()]+)(?:\s+"[^"\n]*")?\)/g;

const cells = (row) =>
  row
    .trim()
    .replace(/^\|/, "")
    .replace(/(^|[^\\])\|$/, "$1")
    .split(/(?<!\\)\|/)
    .map((cell) => cell.trim().replaceAll("\\|", "|"));
const starts = (line, next) =>
  FENCE.test(line) ||
  HEADING.test(line) ||
  RULE.test(line) ||
  QUOTE.test(line) ||
  ITEM.test(line) ||
  DETAILS.test(line) ||
  (line.includes("|") && next?.includes("-") && DIVIDER.test(next));

function table(lines, at, image) {
  const names = cells(lines[at]);
  const sides = cells(lines[at + 1]).map((cell) =>
    cell.endsWith(":") ? (cell.startsWith(":") ? "center" : "end") : "",
  );
  const value = node("table");
  const row = (texts, tag) => {
    const line = node("tr");
    names.forEach((_, index) => {
      const cell = node(tag);
      if (tag === "th") cell.setAttribute("scope", "col");
      if (sides[index]) cell.dataset.align = sides[index];
      cell.append(...inline(texts[index] ?? "", image));
      line.append(cell);
    });
    return line;
  };
  const head = node("thead");
  head.append(row(names, "th"));
  const body = node("tbody");
  at += 2;
  for (; at < lines.length && lines[at].trim() && lines[at].includes("|"); at++)
    body.append(row(cells(lines[at]), "td"));
  value.append(head, body);
  // Wide tables scroll by themselves.
  const frame = node("div", null, "md-table");
  frame.append(value);
  return [frame, at];
}
function list(lines, at, show, depth) {
  const [, , first] = ITEM.exec(lines[at]);
  const ordered = /\d/.test(first);
  const value = node(ordered ? "ol" : "ul");
  if (ordered && parseInt(first, 10) !== 1) value.start = parseInt(first, 10);
  const own = ITEM.exec(lines[at])[1].length;
  while (at < lines.length) {
    const item = ITEM.exec(lines[at]);
    if (!item || item[1].length !== own || /\d/.test(item[2]) !== ordered || RULE.test(lines[at])) break;
    // What belongs to the item: the lines indented under it, and those that go on with it.
    const indent = own + item[2].length + 1;
    const inside = [item[3]];
    for (at++; at < lines.length; at++) {
      const line = lines[at];
      const deep = line.length - line.trimStart().length;
      if (!line.trim()) {
        const next = lines[at + 1] ?? "";
        if (next.trim() && next.length - next.trimStart().length > own) inside.push("");
        else break;
      } else if (deep > own) inside.push(line.slice(Math.min(deep, indent)));
      else if (starts(line, lines[at + 1])) break;
      else inside.push(line);
    }
    const entry = node("li");
    const task = /^\[([ xX])\]\s+/.exec(inside[0]);
    if (task) {
      inside[0] = inside[0].slice(task[0].length);
      const box = node("input");
      box.type = "checkbox";
      box.disabled = true;
      box.checked = task[1] !== " ";
      entry.className = "md-task";
      entry.append(box);
    }
    entry.append(...tight(blocks(inside, show, depth + 1)));
    value.append(entry);
    while (at < lines.length && !lines[at].trim() && ITEM.test(lines[at + 1] ?? "")) at++;
  }
  return [value, at];
}
// An item of one paragraph is its words, without the paragraph.
const tight = (nodes) =>
  nodes[0]?.tagName?.toLowerCase() === "p" && nodes.filter((n) => n.tagName?.toLowerCase() === "p").length === 1
    ? [...nodes[0].childNodes, ...nodes.slice(1)]
    : nodes;

function blocks(lines, show, depth = 0) {
  const { image, images } = show;
  const out = [];
  if (depth > DEPTH) return [node("p", lines.join("\n"))];
  let at = 0;
  while (at < lines.length) {
    const line = lines[at];
    if (!line.trim()) {
      at++;
      continue;
    }
    const fence = FENCE.exec(line);
    if (fence) {
      const code = [];
      const end = new RegExp(`^ {0,3}${fence[1][0]}{${fence[1].length},}\\s*$`);
      for (at++; at < lines.length && !end.test(lines[at]); at++) code.push(lines[at]);
      at++;
      const block = node("pre");
      block.append(node("code", code.join("\n")));
      out.push(block);
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading) {
      // The page has its own h1 and h2.
      const value = node(`h${Math.min(6, heading[1].length + 2)}`);
      value.append(...inline(heading[2], image));
      out.push(value);
      at++;
      continue;
    }
    if (RULE.test(line)) {
      out.push(node("hr"));
      at++;
      continue;
    }
    if (QUOTE.test(line)) {
      const inside = [];
      for (; at < lines.length && lines[at].trim() && (QUOTE.test(lines[at]) || !starts(lines[at])); at++)
        inside.push(lines[at].replace(QUOTE, ""));
      const value = node("blockquote");
      value.append(...blocks(inside, show, depth + 1));
      out.push(value);
      continue;
    }
    if (ITEM.test(line)) {
      const [value, next] = list(lines, at, show, depth);
      out.push(value);
      at = next;
      continue;
    }
    const details = DETAILS.exec(line);
    if (details) {
      const last = details[2].search(/<\/details>/i);
      const inside = [last < 0 ? details[2] : details[2].slice(0, last)];
      let summary = details[1];
      let open = 1;
      for (at++; last < 0 && at < lines.length; at++) {
        if (/^\s*<details>/i.test(lines[at])) open++;
        const end = lines[at].search(/<\/details>/i);
        if (end >= 0 && !--open) {
          inside.push(lines[at].slice(0, end));
          break;
        }
        const named = summary == null && /^\s*<summary>(.*?)<\/summary>\s*(.*)$/i.exec(lines[at]);
        if (named) {
          summary = named[1];
          inside.push(named[2]);
        } else inside.push(lines[at]);
      }
      if (last < 0) at++;
      const value = node("details");
      const name = node("summary");
      name.append(...inline(summary || "Details", image));
      value.append(name, ...blocks(inside, show, depth + 1));
      out.push(value);
      continue;
    }
    if (line.includes("|") && lines[at + 1]?.includes("-") && DIVIDER.test(lines[at + 1])) {
      const [value, next] = table(lines, at, image);
      out.push(value);
      at = next;
      continue;
    }
    const text = [line];
    for (at++; at < lines.length && lines[at].trim() && !starts(lines[at], lines[at + 1]); at++)
      text.push(lines[at]);
    const paragraph = text.join("\n");
    if (IMAGES.test(paragraph)) {
      // Images by themselves stand between paragraphs, several of them together.
      const shown = images([...paragraph.matchAll(EACH_IMAGE)].map(([, alt, to]) => ({ to, alt })));
      if (shown) {
        out.push(shown);
        continue;
      }
    }
    const value = node("p");
    value.append(...inline(paragraph.trim(), image));
    out.push(value);
  }
  return out;
}
/**
 * A text's nodes. `image(to, alt)` makes the node of an image in a line, and `images(list)`
 * of the images that stand by themselves; without them (or when they return null) images
 * are left as they were written.
 */
export function markdown(text, { image = () => null, images = () => null } = {}) {
  const source = String(text ?? "").replace(/\r\n?/g, "\n").replaceAll("\t", "    ");
  return blocks(source.split("\n"), { image, images });
}
/** A text in a frame of its own, styled as an article. */
export function article(text, show) {
  const value = node("div", null, "md");
  value.append(...markdown(text, show));
  return value;
}
