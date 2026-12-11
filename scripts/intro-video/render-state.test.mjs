import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { buildIntroHtml } from "./build-html.mjs";
import { createStateRenderer } from "./render-state.mjs";
import { buildCaptureAndNodesScript } from "./timeline-capture-and-nodes.mjs";
import { buildCollabAndExportScript } from "./timeline-collab-and-export.mjs";

const version = "bach-bwv846-ishizaka-cc0-v3-104s";
const html = buildIntroHtml({}, version);
const state = vm.runInNewContext(
  buildCaptureAndNodesScript() + buildCollabAndExportScript() + ";state",
);

function fixture() {
  const nodes = new Map();
  for (const match of html.matchAll(/<[^<>]*\bid="([^"]+)"[^<>]*>/g)) {
    const attrs = new Map([...match[0].matchAll(/([\w:-]+)="([^"]*)"/g)]
      .map(([, key, value]) => [key, value]));
    nodes.set(match[1], {
      attrs,
      textContent: "",
      getAttribute: (name) => attrs.get(name) ?? null,
      setAttribute: (name, value) => attrs.set(name, value),
      removeAttribute: (name) => attrs.delete(name),
    });
  }
  const render = createStateRenderer((id) => {
    assert.ok(nodes.has(id), `missing SVG element ${id}`);
    return nodes.get(id);
  });
  return {
    render,
    snapshot: () => [...nodes].map(([id, node]) =>
      [id, [...node.attrs].sort(([a], [b]) => a.localeCompare(b)), node.textContent]),
    nodes,
  };
}

test("preflight rewind and random seeks match fresh real timeline renders", () => {
  const reused = fixture();
  for (let t = 0; t <= 104; t += 0.25) reused.render(state(t));
  for (const t of [0, 11.75, 104, 35, 2.7, 95, 72, 0, 11.75]) {
    reused.render(state(t));
    const direct = fixture();
    direct.render(state(t));
    assert.deepEqual(reused.snapshot(), direct.snapshot(), `seek ${t}`);
  }
  assert.equal(reused.nodes.get("art-result").getAttribute("transform"), "translate(810 170)");
});

test("omitted text and newly introduced attributes return to initial values", () => {
  const attrs = new Map([["transform", "initial"]]);
  const node = {
    textContent: "original text",
    getAttribute: (name) => attrs.get(name) ?? null,
    setAttribute: (name, value) => attrs.set(name, value),
    removeAttribute: (name) => attrs.delete(name),
  };
  const render = createStateRenderer(() => node);
  render({ item: { transform: "later", opacity: 0.5, text: "later text" } });
  render({});
  assert.deepEqual([...attrs], [["transform", "initial"]]);
  assert.equal(node.textContent, "original text");
});

test("unknown and archived fallback scores cannot carry the studio attribution", () => {
  for (const value of [undefined, "", `${version}-offline-fallback`, "other"]) {
    assert.throws(() => buildIntroHtml({}, value), /verified Ishizaka studio score/);
  }
  assert.match(html, /Kimiko Ishizaka/);
  assert.match(html, /const applyState = \(function createStateRenderer/);
});
