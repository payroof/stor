import test from "node:test";
import assert from "node:assert/strict";
import {
  bindHelp,
  emptyState,
  initializeUI,
  setIconLabel,
} from "../web/ui.js";

// A deliberately small DOM double: these tests exercise presentation behavior
// without starting a browser, installing dependencies or rendering screenshots.
class Element {
  constructor(tag, namespaceURI) {
    this.tag = tag;
    this.namespaceURI = namespaceURI;
    this.children = [];
    this.attributes = new Map();
    this.listeners = new Map();
    this.hidden = false;
    this.dataset = {};
    this.textContent = "";
    this.classList = {
      add: (...names) => {
        this.className = [this.className || "", ...names].join(" ").trim();
      },
    };
  }
  setAttribute(key, value) {
    this.attributes.set(key, String(value));
  }
  getAttribute(key) {
    return this.attributes.get(key) ?? null;
  }
  hasAttribute(key) {
    return this.attributes.has(key);
  }
  append(...values) {
    this.children.push(...values);
  }
  prepend(...values) {
    this.children.unshift(...values);
  }
  replaceChildren(...values) {
    this.children = values;
  }
  replaceWith(value) {
    this.replacement = value;
  }
  remove() {
    this.removed = true;
  }
  querySelector(selector) {
    const tags = selector.split(",").map((tag) => tag.trim());
    for (const child of this.children) {
      if (!(child instanceof Element)) continue;
      if (tags.includes(child.tag)) return child;
      const found = child.querySelector(selector);
      if (found) return found;
    }
    return null;
  }
  get firstElementChild() {
    return this.children[0] ?? null;
  }
  get tagName() {
    return this.tag.toUpperCase();
  }
  addEventListener(event, handler) {
    this.listeners.set(event, handler);
  }
  dispatch(event, value = {}) {
    this.listeners.get(event)?.(value);
  }
  focus() {
    this.focused = true;
  }
  querySelectorAll(selector) {
    assert.equal(selector, "[id]");
    return this.children.filter(
      (value) => value.id || value.hasAttribute("id"),
    );
  }
}
function withDOM(work, { controls = [], storage } = {}) {
  const previousDocument = globalThis.document,
    previousStorage = globalThis.localStorage;
  const header = new Element("div");
  globalThis.document = {
    createElement: (tag) => new Element(tag),
    createElementNS: (namespace, tag) => new Element(tag, namespace),
    documentElement: { dataset: {} },
    addEventListener() {},
    querySelectorAll: (selector) =>
      selector === "[data-icon]" ? controls : [],
    querySelector: () => header,
  };
  globalThis.localStorage = storage;
  try {
    work({ header, document: globalThis.document });
  } finally {
    if (previousDocument === undefined) delete globalThis.document;
    else globalThis.document = previousDocument;
    if (previousStorage === undefined) delete globalThis.localStorage;
    else globalThis.localStorage = previousStorage;
  }
}

// A (i) with its details, as a page has them.
function detail(text, name) {
  const control = new Element("div");
  const button = new Element("button");
  const content = new Element("div");
  button.setAttribute("aria-label", name);
  button.setAttribute("aria-expanded", "false");
  content.textContent = text;
  content.id = "detail";
  content.hidden = true;
  control.append(button, content);
  bindHelp(control, button, content);
  return control;
}

test("help opens by activation and closes by Escape with focus restored", () =>
  withDOM(() => {
    const control = detail("Private explanatory content", "Delivery help");
    const [button, content] = control.children;
    assert.equal(content.hidden, true);
    button.dispatch("click");
    assert.equal(content.hidden, false);
    assert.equal(button.getAttribute("aria-expanded"), "true");
    let stopped = false;
    control.dispatch("keydown", {
      key: "Escape",
      preventDefault() {},
      stopPropagation() {
        stopped = true;
      },
    });
    assert.equal(content.hidden, true);
    assert.equal(button.getAttribute("aria-expanded"), "false");
    assert.equal(button.focused, true);
    assert.equal(stopped, true);
  }));

test("initialization preserves bag counters and themes work without storage", () => {
  const bag = new Element("button");
  bag.dataset.icon = "bag";
  bag.textContent = "Bag 3";
  bag.setAttribute("aria-label", "Open bag");
  bag.setAttribute("data-icon-only", "");
  const count = new Element("span");
  count.id = "cart-count";
  count.textContent = "3";
  bag.append(count);
  const storage = {
    getItem() {
      throw new Error("unavailable");
    },
    setItem() {
      throw new Error("unavailable");
    },
  };
  withDOM(
    ({ header, document }) => {
      initializeUI();
      assert.equal(bag.children[0].tag, "svg");
      assert.equal(bag.children[1], count);
      assert.equal(bag.getAttribute("aria-label"), "Open bag");
      const theme = header.children[0];
      assert.equal(document.documentElement.dataset.theme, "light");
      theme.dispatch("click");
      assert.equal(document.documentElement.dataset.theme, "dark");
      theme.dispatch("click");
      assert.equal(document.documentElement.dataset.theme, "light");
      assert.match(theme.getAttribute("aria-label"), /Switch to Dark/);
    },
    { controls: [bag], storage },
  );
});

test("icon-only action labels stay text-free with an accessible name", () =>
  withDOM(() => {
    const button = new Element("button");
    setIconLabel(button, "Play", "start");
    assert.deepEqual(
      button.children.map((child) => child.tag),
      ["svg"],
    );
    assert.equal(button.getAttribute("aria-label"), "Play");
    assert.equal(button.title, "Play");
    setIconLabel(button, "Pause", "pause");
    assert.deepEqual(
      button.children.map((child) => child.tag),
      ["svg"],
    );
    assert.equal(button.getAttribute("aria-label"), "Pause");
    assert.equal(
      button.children[0].children[0].getAttribute("d"),
      "M8 5v14M16 5v14",
    );
  }));

test("help supports mouse and focus dismissal and remains an overlay", () =>
  withDOM(() => {
    const control = detail("Contextual detail", "Product information");
    control.contains = (value) => control.children.includes(value);
    const [button, content] = control.children;
    assert.equal(content.getAttribute("popover"), "manual");
    assert.equal(button.getAttribute("aria-describedby"), content.id);
    control.dispatch("pointerenter", { pointerType: "touch" });
    assert.equal(content.hidden, true);
    control.dispatch("pointerenter", { pointerType: "mouse" });
    assert.equal(content.hidden, false);
    control.dispatch("focusout", { relatedTarget: null });
    assert.equal(content.hidden, true);
    button.dispatch("click");
    control.dispatch("pointerleave", { pointerType: "mouse" });
    assert.equal(content.hidden, true);
  }));

test("empty lists share one layout: icon badge, title, optional action", () =>
  withDOM(() => {
    const button = new Element("button");
    const value = emptyState("bag", "Your bag is empty", button);
    assert.equal(value.className, "empty");
    const [badge, title, action] = value.children;
    assert.equal(badge.className, "empty-icon");
    assert.equal(badge.children[0].tag, "svg");
    assert.equal(title.tag, "h3");
    assert.equal(title.textContent, "Your bag is empty");
    assert.equal(action, button);
    assert.equal(emptyState("box", "No products").children.length, 2);
  }));
