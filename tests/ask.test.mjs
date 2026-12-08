import test from "node:test";
import assert from "node:assert/strict";
import { questionFields, saleLabel, unanswered, whenLabel } from "../web/ui.js";

// A deliberately small DOM double, as in library.test.mjs. Setting innerHTML is an error:
// merchant text must only ever reach the page as text or as an attribute.
class Element {
  constructor(tag) {
    this.tag = tag;
    this.children = [];
    this.attributes = new Map();
    this.textContent = "";
    this.className = "";
    this.value = "";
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
}
function withDOM(work) {
  const previous = globalThis.document;
  globalThis.document = { createElement: (tag) => new Element(tag) };
  try {
    return work();
  } finally {
    if (previous === undefined) delete globalThis.document;
    else globalThis.document = previous;
  }
}
const elements = (value) =>
  value instanceof Element ? [value, ...value.children.flatMap(elements)] : [];

test("a question is a label and a field, optional ones marked, filled in with earlier answers", () => {
  withDOM(() => {
    const questions = [
      { text: "Your name", required: true },
      { text: "Anything else?", required: false },
    ];
    const { element, inputs, read } = questionFields(questions, ["Ada"], "q");
    assert.equal(inputs.length, 2);
    const labels = elements(element).filter((e) => e.tag === "label");
    assert.deepEqual(
      labels.map((l) => l.textContent),
      ["Your name", "Anything else?"],
    );
    // Only the optional one says so, and each label points at its field.
    assert.equal(labels[0].children.length, 0);
    assert.equal(labels[1].children[0].textContent, "(optional)");
    assert.deepEqual(
      labels.map((l) => l.htmlFor),
      inputs.map((i) => i.id),
    );
    assert.deepEqual(
      inputs.map((i) => i.getAttribute("aria-required")),
      ["true", "false"],
    );
    assert.ok(inputs.every((i) => i.tag === "textarea" && i.maxLength === 1000));
    assert.deepEqual(read(), ["Ada", ""]);
    inputs[1].value = "  a note \n";
    assert.deepEqual(read(), ["Ada", "a note"]);
    assert.deepEqual(questionFields([]).read(), []);
    assert.deepEqual(questionFields(undefined).read(), []);
  });
});

test("what a merchant wrote as a question, or a buyer as an answer, never becomes markup", () => {
  withDOM(() => {
    const hostile = [{ text: '<img src=x onerror="alert(1)">', required: true }];
    const { element, inputs, read } = questionFields(hostile, ["<script>alert(1)</script>"]);
    const tags = elements(element).map((e) => e.tag);
    assert.deepEqual([...new Set(tags)].sort(), ["div", "label", "textarea"]);
    assert.equal(elements(element).find((e) => e.tag === "label").textContent, hostile[0].text);
    assert.equal(inputs[0].value, "<script>alert(1)</script>");
    assert.deepEqual(read(), ["<script>alert(1)</script>"]);
  });
});

test("a required question without an answer is unanswered", () => {
  const questions = [
    { text: "Name", required: true },
    { text: "Note", required: false },
  ];
  assert.equal(unanswered(questions, ["Ada", ""]), false);
  assert.equal(unanswered(questions, ["", "x"]), true);
  assert.equal(unanswered(questions, ["  "]), true);
  assert.equal(unanswered(questions, undefined), true);
  assert.equal(unanswered([], []), false);
  assert.equal(unanswered(undefined, undefined), false);
});

test("a product not yet on sale says when, with the date as the library shows it", () => {
  assert.equal(whenLabel("2026-12-24T00:00:00Z"), "2026-12-24");
  assert.equal(whenLabel("2026-12-24T18:30:00Z"), "2026-12-24 18:30 UTC");
  for (const bad of ["", null, undefined, "soon", "24/12/2026"]) assert.equal(whenLabel(bad), "");
  assert.equal(
    saleLabel({ on_sale: false, on_sale_from: "2026-12-24T00:00:00Z" }),
    "On sale from 2026-12-24",
  );
  // Only the server's word counts, and only with a date to show.
  assert.equal(saleLabel({ on_sale: true, on_sale_from: "2999-01-01T00:00:00Z" }), "");
  assert.equal(saleLabel({ on_sale: false, on_sale_from: null }), "");
  assert.equal(saleLabel({ on_sale: false, on_sale_from: "<b>soon</b>" }), "");
  assert.equal(saleLabel({}), "");
  assert.equal(saleLabel(undefined), "");
});
