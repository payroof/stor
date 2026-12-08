import test from "node:test";
import assert from "node:assert/strict";
import { libraryItem, linkify, mediaNode, richText } from "../web/ui.js";

// A deliberately small DOM double, as in presentation.test.mjs. Setting innerHTML is an
// error: merchant text must only ever reach the page as text or as an attribute.
class Element {
  constructor(tag) {
    this.tag = tag;
    this.children = [];
    this.attributes = new Map();
    this.listeners = new Map();
    this.classList = { add() {} };
    this.textContent = "";
    this.className = "";
  }
  set innerHTML(value) {
    throw new Error(`innerHTML set to ${value}`);
  }
  setAttribute(key, value) {
    this.attributes.set(key, String(value));
  }
  getAttribute(key) {
    return this.attributes.get(key) ?? null;
  }
  append(...values) {
    this.children.push(...values);
  }
  replaceWith(value) {
    this.replacement = value;
  }
  addEventListener(event, handler) {
    this.listeners.set(event, handler);
  }
}
function withDOM(work) {
  const previous = globalThis.document;
  globalThis.document = {
    createElement: (tag) => new Element(tag),
    createElementNS: (_, tag) => new Element(tag),
  };
  try {
    return work();
  } finally {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  }
}
// Every element below `value`, depth first.
const elements = (value) =>
  value instanceof Element ? [value, ...value.children.flatMap(elements)] : [];

test("links in a text are https addresses without the punctuation around them", () => {
  assert.deepEqual(linkify("no links here"), [{ text: "no links here" }]);
  assert.deepEqual(linkify(""), []);
  assert.deepEqual(linkify(null), []);
  assert.deepEqual(linkify("See https://example.com/a?b=1#c, then (https://example.com/x)."), [
    { text: "See " },
    { text: "https://example.com/a?b=1#c", href: "https://example.com/a?b=1#c" },
    { text: ", then (" },
    { text: "https://example.com/x", href: "https://example.com/x" },
    { text: ")." },
  ]);
  // A parenthesis the link opened stays in it. Several links, and line breaks, are kept.
  assert.deepEqual(linkify("https://example.com/a_(b)\nhttps://example.org!"), [
    { text: "https://example.com/a_(b)", href: "https://example.com/a_(b)" },
    { text: "\n" },
    { text: "https://example.org", href: "https://example.org/" },
    { text: "!" },
  ]);
  // Only https: nothing else is a link, however it is written.
  for (const text of [
    "http://example.com",
    "javascript:alert(1)",
    "data:text/html,x",
    "ftp://example.com",
    "https://",
    "xhttp://example.com",
  ])
    assert.equal(
      linkify(text).some((part) => part.href),
      false,
      text,
    );
  assert.equal(linkify("https://user:secret@example.com/").some((part) => part.href), false);
  // Markup is plain text, whole.
  const hostile = '<img src=x onerror="alert(1)"> <script>x</script>';
  assert.deepEqual(linkify(hostile), [{ text: hostile }]);
});

test("text reaches the page as text, with links as anchors that open safely", () =>
  withDOM(() => {
    const hostile = '<img src=x onerror="alert(1)"> Read https://example.com/guide.\nThen <b>this</b>';
    const paragraph = richText(hostile);
    assert.equal(paragraph.tag, "p");
    assert.equal(paragraph.className, "library-text");
    const anchors = elements(paragraph).filter((value) => value.tag === "a");
    assert.equal(anchors.length, 1);
    assert.equal(anchors[0].href, "https://example.com/guide");
    assert.equal(anchors[0].rel, "noopener noreferrer");
    assert.equal(anchors[0].target, "_blank");
    assert.equal(anchors[0].textContent, "https://example.com/guide");
    // Everything else is a string for the page to show as it is, markup and all.
    const strings = paragraph.children.filter((value) => typeof value === "string");
    assert.deepEqual(strings, [
      '<img src=x onerror="alert(1)"> Read ',
      ".\nThen <b>this</b>",
    ]);
    assert.equal(
      elements(paragraph).filter((value) => value !== paragraph && value !== anchors[0]).length,
      0,
    );
  }));

test("an item shows its date, title, text and each media by its type", () =>
  withDOM(() => {
    const item = libraryItem({
      id: "itm_1",
      date: "2026-03-01T09:30:00Z",
      title: "<i>Season</i> 2",
      text: "Watch https://example.com/x",
      media: [
        { type: "image", url: "https://shop.example/media/a", name: "Cover" },
        { type: "video", url: "https://shop.example/media/b", name: "Episode 1" },
        { type: "audio", url: "https://shop.example/media/c" },
        { type: "file", url: "https://shop.example/media/d", name: "Guide.pdf" },
        { type: "link", url: "https://example.com/more" },
        { type: "image", url: "javascript:alert(1)" },
        { type: "video" },
      ],
    });
    assert.equal(item.tag, "article");
    const [when, title] = item.children;
    assert.deepEqual([when.tag, when.textContent, when.getAttribute("datetime")], [
      "time",
      "2026-03-01",
      "2026-03-01T09:30:00Z",
    ]);
    assert.deepEqual([title.tag, title.textContent], ["h3", "<i>Season</i> 2"]);
    const all = elements(item);
    const [image, video, audio] = ["img", "video", "audio"].map((tag) =>
      all.find((value) => value.tag === tag),
    );
    assert.deepEqual([image.src, image.alt, image.loading, image.referrerPolicy], [
      "https://shop.example/media/a",
      "Cover",
      "lazy",
      "no-referrer",
    ]);
    assert.deepEqual(
      [video.src, video.getAttribute("controls"), video.getAttribute("preload")],
      ["https://shop.example/media/b", "", "metadata"],
    );
    assert.deepEqual([audio.src, audio.getAttribute("controls"), audio.getAttribute("preload")], [
      "https://shop.example/media/c",
      "",
      "metadata",
    ]);
    // A file or a link is an anchor named by what it is, and opens in a new tab.
    const links = all.filter((value) => value.className === "library-link");
    assert.deepEqual(
      links.map((link) => [link.href, link.rel, link.children.at(-1).textContent]),
      [
        ["https://shop.example/media/d", "noopener noreferrer", "Guide.pdf"],
        ["https://example.com/more", "noopener noreferrer", "example.com"],
      ],
    );
    // A media without a safe address is left out, not shown broken.
    assert.equal(all.filter((value) => ["img", "video"].includes(value.tag)).length, 2);
    // A broken image becomes a link to the same file.
    image.listeners.get("error")();
    assert.equal(image.replacement.className, "library-link");
    assert.equal(image.replacement.href, "https://shop.example/media/a");
  }));

test("an item with only some of its parts shows only those", () =>
  withDOM(() => {
    const bare = libraryItem({ id: "itm_2", date: null, title: "Hello", text: "", media: [] });
    assert.deepEqual(
      bare.children.map((value) => value.tag),
      ["h3"],
    );
    const media = libraryItem({ id: "itm_3", title: "", text: "", media: [{ type: "audio", url: "https://x.example/a.mp3" }] });
    assert.deepEqual(
      elements(media).map((value) => value.tag),
      ["article", "div", "audio"],
    );
    assert.equal(mediaNode(null), null);
    assert.equal(mediaNode({ type: "file", url: "not a url" }), null);
  }));
