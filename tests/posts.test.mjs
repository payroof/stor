import test from "node:test";
import assert from "node:assert/strict";
import { linkify } from "../web/ui.js";
import { linkTarget, markdown } from "../web/markdown.js";
import { contentsLabel, lockLabel } from "../web/paywall.js";
import { fitOf } from "../web/picture.js";
import { clockLabel, nextRate, stepTo } from "../web/player.js";
import { layoutOf, mediaNodes, postNode } from "../web/posts.js";
import {
  actionLabel,
  countable,
  priceTerm,
  stockLabel,
} from "../web/products.js";

// A deliberately small DOM double, as in presentation.test.mjs. Setting innerHTML is an
// error: merchant text must only ever reach the page as text or as an attribute.
class Element {
  constructor(tag) {
    this.tag = tag;
    this.children = [];
    this.attributes = new Map();
    this.listeners = new Map();
    this.dataset = {};
    this.classList = {
      add: (name) => (this.className = `${this.className} ${name}`.trim()),
      remove: () => {},
      toggle: () => {},
    };
    this.style = { setProperty: () => {} };
    this.currentTime = 0;
    this.playbackRate = 1;
    this.paused = true;
    this.textContent = "";
    this.className = "";
  }
  set innerHTML(value) {
    throw new Error(`innerHTML set to ${value}`);
  }
  setAttribute(key, value) {
    this.attributes.set(key, String(value));
  }
  get tagName() {
    return this.tag.toUpperCase();
  }
  get childNodes() {
    return this.textContent ? [this.textContent, ...this.children] : this.children;
  }
  getAttribute(key) {
    return this.attributes.get(key) ?? null;
  }
  append(...values) {
    this.children.push(...values);
  }
  replaceChildren(...values) {
    this.children = values;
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
// A node as the HTML it amounts to, so a whole text can be compared at once.
const html = (value) => {
  if (Array.isArray(value)) return value.map(html).join("");
  if (typeof value === "string")
    return value.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
  const attributes = [
    value.href ? ` href="${value.href}"` : "",
    value.start ? ` start="${value.start}"` : "",
    value.type === "checkbox" ? (value.checked ? " checked" : "") : "",
  ].join("");
  return `<${value.tag}${attributes}>${value.childNodes.map(html).join("")}</${value.tag}>`;
};
const rendered = (text, show) => withDOM(() => html(markdown(text, show)));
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


test("markdown makes the elements it means", () => {
  for (const [text, expected] of [
    ["Hello **bold** and *it*, ~~old~~ `a*b*`", "<p>Hello <strong>bold</strong> and <em>it</em>, <s>old</s> <code>a*b*</code></p>"],
    ["***both***", "<p><strong><em>both</em></strong></p>"],
    ["snake_case_name and 2 * 3 * 4", "<p>snake_case_name and 2 * 3 * 4</p>"],
    ["\\*not\\* it", "<p>*not* it</p>"],
    ["# One\n## Two ##", "<h3>One</h3><h4>Two</h4>"],
    ["one\ntwo\n\nthree", "<p>one<br></br>two</p><p>three</p>"],
    ["---", "<hr></hr>"],
    ["> a\n> b\n\nc", "<blockquote><p>a<br></br>b</p></blockquote><p>c</p>"],
    ["- a\n- b\n  - c\n- d", "<ul><li>a</li><li>b<ul><li>c</li></ul></li><li>d</li></ul>"],
    ["3. a\n4. b", '<ol start="3"><li>a</li><li>b</li></ol>'],
    ["- [x] done\n- [ ] not", "<ul><li><input checked></input>done</li><li><input></input>not</li></ul>"],
    ["```js\n<b>*x*</b>\n```\nafter", "<pre><code>&lt;b&gt;*x*&lt;/b&gt;</code></pre><p>after</p>"],
    [
      "| a | b |\n| --- | --: |\n| 1 \\| 2 | **3** |",
      "<div><table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1 | 2</td><td><strong>3</strong></td></tr></tbody></table></div>",
    ],
    ["<mark>m</mark> H<sub>2</sub>O<br>x", "<p><mark>m</mark> H<sub>2</sub>O<br></br>x</p>"],
    [
      "<details><summary>More</summary>\n\nhidden **text**\n</details>\nafter",
      "<details><summary>More</summary><p>hidden <strong>text</strong></p></details><p>after</p>",
    ],
    ["<details><summary>S</summary>in</details>\nafter", "<details><summary>S</summary><p>in</p></details><p>after</p>"],
    ["[site](https://example.com) and [here](/membership/pro)", '<p><a href="https://example.com/">site</a> and <a href="/membership/pro">here</a></p>'],
    ["see https://example.com/a_b_c.", '<p>see <a href="https://example.com/a_b_c">https://example.com/a_b_c</a>.</p>'],
    ["[https://a.example](https://b.example)", '<p><a href="https://b.example/">https://a.example</a></p>'],
    ["", ""],
  ])
    assert.equal(rendered(text), expected, text);
});

test("nothing a merchant writes becomes markup or an unsafe link", () => {
  for (const text of [
    '<img src=x onerror="alert(1)">',
    "<script>alert(1)</script>",
    '<b onclick="x">y</b>',
    "<iframe src=https://example.com></iframe>",
    "<svg/onload=alert(1)>",
  ])
    assert.equal(
      rendered(text).replaceAll(/<\/?(?:p|br|a)(?: href="https:[^"]*")?>/g, "").includes("<"),
      false,
      text,
    );
  for (const to of ["javascript:alert(1)", "data:text/html,x", "//evil.example", "/v1/cart", "/media/token", "/readyz", "/shop/..", "/shop/../v1", "/shop/a?b", "https://u:p@example.com"]) {
    assert.equal(linkTarget(to), null, to);
    assert.equal(rendered(`[x](${to})`).includes('href="java'), false);
  }
  for (const page of ["/", "/photos", "/blog/how-i-ship", "/medialab/v1"])
    assert.deepEqual(linkTarget(page), { href: page, here: true });
  assert.deepEqual(linkTarget("mailto:me@example.com"), { href: "mailto:me@example.com" });
});

test("a hostile text costs little", () => {
  const start = performance.now();
  for (const text of ["*", "**a", "[", "![", "<b>", "> ", "`", "~~", "![a](1) ", "_a ", "- ", "| a ", "<details>"])
    withDOM(() => markdown(`${text.repeat(20_000)}x`));
  withDOM(() => markdown(Array.from({ length: 5_000 }, (_, i) => `${" ".repeat(i % 60)}- a`).join("\n")));
  assert.ok(performance.now() - start < 5_000, `${performance.now() - start} ms`);
});

const image = (name) => ({ type: "image", url: `https://shop.example/media/${name}`, name });

test("a post is its text with the files it places, then the files it doesn't", () =>
  withDOM(() => {
    const post = {
      id: "trip",
      title: "<i>Trip</i>",
      published_at: "2026-03-01T09:30:00Z",
      free: true,
      locked: false,
      layout: "slider",
      words: 5,
      body: "Before\n\n![A view](2)\n\nAfter https://example.com/x",
      media: [
        image("a.jpg"),
        image("b.jpg"),
        { type: "video", url: "https://shop.example/media/v", name: "Clip" },
        { type: "audio", url: "https://shop.example/media/s", name: "Song" },
        { type: "file", url: "https://shop.example/media/d", name: "Guide.pdf" },
        { type: "link", url: "https://example.com/more" },
        { type: "image", url: "javascript:alert(1)" },
        null,
      ],
    };
    const all = elements(postNode(post));
    assert.equal(all.find((value) => value.className === "post-title").children[0].textContent, "<i>Trip</i>");
    const images = all.filter((value) => value.tag === "img");
    // The one the text names first, then the rest: each once, and none with an unsafe address.
    assert.deepEqual(images.map((value) => value.src), [
      "https://shop.example/media/b.jpg",
      "https://shop.example/media/a.jpg",
    ]);
    assert.ok(images.every((value) => value.loading === "lazy" && value.referrerPolicy === "no-referrer"));
    for (const tag of ["video", "audio"]) {
      const player = all.filter((value) => value.tag === tag);
      assert.equal(player.length, 1);
      assert.equal(player[0].preload, "metadata");
      // The controls are the store's own.
      assert.equal(player[0].getAttribute("controls"), null);
    }
    const cards = all.filter((value) => value.tag === "a" && value.className === "file-card");
    assert.deepEqual(
      cards.map((value) => [value.href, value.rel, value.children[1].children[0].textContent]),
      [
        ["https://shop.example/media/d", "noopener noreferrer", "Guide.pdf"],
        ["https://example.com/more", "noopener noreferrer", "example.com"],
      ],
    );
  }));

test("images in a row are one gallery, laid out as the post says", () =>
  withDOM(() => {
    const list = ["1", "2", "3", "4", "5", "6", "7", "8"].map(image);
    const classes = (layout, count, options) =>
      mediaNodes(list.slice(0, count), layout, options).map((value) => value.className);
    assert.deepEqual(classes("masonry", 1), ["images single"]);
    assert.deepEqual(classes("auto", 3), ["images grid"]);
    assert.deepEqual(classes("masonry", 5), ["images masonry"]);
    assert.equal(layoutOf("carousel", 3), "grid");
    // The feed shows a few of many and says how many more there are.
    const [frame] = mediaNodes(list, "grid");
    const tiles = frame.children;
    assert.equal(tiles.length, 6);
    assert.equal(tiles[5].children.at(-1).textContent, "+2");
    assert.equal(mediaNodes(list, "grid", { full: true })[0].children.length, 8);
    // A file between images parts them.
    const mixed = [list[0], { type: "audio", url: "https://x.example/a.mp3" }, list[1], list[2]];
    assert.deepEqual(
      mediaNodes(mixed, "stack").map((value) => value.className),
      ["images single", "player audio", "images stack"],
    );
  }));

test("a locked post says what is inside and what opens it", () =>
  withDOM(() => {
    const picked = [];
    const unlock = [
      { sku: "issue-1", kind: "post", title: "Issue 1", price: "$3", access: "lifetime" },
      { sku: "club", kind: "subscription", title: "Club", price: "$10", access: "1 month" },
    ];
    const post = {
      id: "issue-1",
      title: "Issue 1",
      teaser: "A *long* read",
      published_at: "2026-03-01T09:30:00Z",
      free: false,
      locked: true,
      contains: { image: 3, video: 1 },
      words: 900,
      unlock,
    };
    const card = postNode(post, { unlock: (offer) => picked.push(offer.sku) });
    const buttons = elements(card).filter((value) => value.tag === "button");
    assert.deepEqual(
      buttons.map((value) => value.children.slice(1).map((part) => part.textContent)),
      [["Unlock", "$3"], ["Club", "$10 / month"]],
    );
    buttons[1].listeners.get("click")();
    assert.deepEqual(picked, ["club"]);
    // The way for this one post comes first, however the offers are listed.
    const turned = postNode({ ...post, unlock: [...unlock].reverse() });
    assert.equal(elements(turned).find((value) => value.className === "button").children[1].textContent, "Unlock");
    assert.equal(contentsLabel(post), "3 images · 1 video · 4 min read");
    assert.equal(lockLabel(post), "Paid post");
    assert.equal(lockLabel({ unlock: [unlock[1]] }), "For members");
    assert.equal(lockLabel({ unlock: [unlock[0]] }), "Paid post");
    assert.equal(contentsLabel({ contains: { audio: 1 }, words: 1 }), "1 recording · 1 word");
    assert.equal(contentsLabel({}), "");
  }));

test("a locked post plays its sample and shows its cover only blurred", () =>
  withDOM(() => {
    const card = postNode({
      id: "song",
      title: "Song",
      published_at: "2026-03-01T09:30:00Z",
      free: false,
      locked: true,
      contains: { audio: 1 },
      preview: [image("cover.jpg"), { type: "audio", url: "https://shop.example/media/s", name: "Part" }],
      unlock: [{ sku: "song", kind: "post", title: "Song", price: "$2", access: "lifetime" }],
    });
    const all = elements(card);
    assert.equal(all.filter((value) => value.tag === "audio").length, 1);
    assert.ok(all.some((value) => value.className === "player-tag" && value.textContent === "Sample"));
    const covers = all.filter((value) => value.tag === "img");
    assert.equal(covers.length, 1);
    const behind = all.find((value) => value.className === "paywall-behind");
    assert.ok(elements(behind).includes(covers[0]));
    assert.equal(behind.getAttribute("aria-hidden"), "true");
  }));

test("a picture of another shape is shown whole, one of the same fills its frame", () => {
  const frame = { width: 400, height: 300 };
  assert.equal(fitOf({ width: 1600, height: 1200 }, frame), "fits");
  assert.equal(fitOf({ width: 1610, height: 1200 }, frame), "fits");
  assert.equal(fitOf({ width: 1200, height: 1600 }, frame), "whole");
  assert.equal(fitOf({ width: 1920, height: 1080 }, frame), "whole");
  // A frame that isn't drawn has no shape to match.
  assert.equal(fitOf({ width: 4, height: 3 }, { width: 0, height: 0 }), "whole");
});

test("a player tells time and steps within the recording", () => {
  assert.equal(clockLabel(0), "0:00");
  assert.equal(clockLabel(187.9), "3:07");
  assert.equal(clockLabel(3727), "1:02:07");
  assert.equal(clockLabel(NaN), "–:––");
  assert.equal(clockLabel(Infinity), "–:––");
  assert.equal(stepTo(2, -5, 60), 0);
  assert.equal(stepTo(58, 5, 60), 60);
  assert.equal(stepTo(0, 5, NaN), 0);
  assert.deepEqual([1, 1.25, 1.5, 2].map(nextRate), [1.25, 1.5, 2, 1]);
});

test("a product is spoken of as what it is", () => {
  assert.deepEqual(stockLabel({ kind: "goods", available: null }), ["In stock", "in"]);
  assert.deepEqual(stockLabel({ kind: "goods", available: 3 }), ["Only 3 left", "low"]);
  assert.deepEqual(stockLabel({ kind: "goods", available: 40 }), ["40 in stock", "in"]);
  assert.deepEqual(stockLabel({ kind: "ticket", available: 1 }), ["1 ticket left", "low"]);
  assert.deepEqual(stockLabel({ kind: "donation" }), ["", "in"]);
  const slot = { kind: "slot", access: "1 month", available: 0 };
  assert.deepEqual(stockLabel(slot), ["Taken", "out"]);
  assert.deepEqual(stockLabel({ ...slot, available: 1 }), ["Free now", "in"]);
  assert.deepEqual(stockLabel({ ...slot, renewal: true }), ["You have it", "in"]);
  assert.deepEqual(stockLabel({ kind: "goods", on_sale: false, on_sale_from: "2027-01-01T00:00:00Z" }), [
    "On sale from 2027-01-01",
    "low",
  ]);
  assert.equal(actionLabel({ kind: "subscription", access: "1 month" }), "Subscribe");
  assert.equal(actionLabel({ kind: "subscription", access: "1 month", renewal: true }), "Renew");
  assert.equal(actionLabel({ kind: "goods" }), "Add to bag");
  assert.equal(priceTerm("1 month"), "/ month");
  assert.equal(priceTerm("3 months"), "/ 3 months");
  assert.equal(priceTerm("lifetime"), "one-time");
  assert.equal(priceTerm(null), "");
  assert.equal(countable({ kind: "download" }), false);
  assert.equal(countable({ kind: "software", access: "lifetime" }), false);
  assert.equal(countable({ kind: "download", access: "1 month" }), true);
  assert.equal(countable({ kind: "goods" }), true);
});
