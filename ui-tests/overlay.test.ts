import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("a click on the pill lands on its button first time, without taking the keyboard", () => {
  const overlay = JSON.parse(read("../src-tauri/tauri.conf.json")).app.windows.find((w: { label: string }) => w.label === "overlay");
  assert.equal(overlay.acceptFirstMouse, true);
  assert.equal(overlay.focusable, false);
});

test("the pill's words are announced from a region that is never hidden", () => {
  const html = read("../src/overlay.html");
  assert.match(html, /<div id="pill"[^>]*><canvas id="wave"><\/canvas><\/div>/);
  assert.match(html, /<div id="said"[^>]*role="status"><\/div>/);
  assert.match(read("../src/overlay.ts"), /said\.textContent = pill\.querySelector/);
});
