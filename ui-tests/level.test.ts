import { test } from "node:test";
import assert from "node:assert/strict";
import { AutoGain, LevelTape, smooth } from "../src/level.ts";

const fresh = (rms: number) => new AutoGain().level(rms, 0.02);

test("quiet, normal and loud are clearly apart", () => {
  const q = fresh(0.005), n = fresh(0.05), l = fresh(0.3);
  assert.ok(q < 0.3 && n > 0.55 && n < 0.8 && l > 0.95);
  assert.ok(n - q > 0.25 && l - n > 0.2);
});

test("normal speech never maxes out, even after 10 s", () => {
  const g = new AutoGain(); let v = 0;
  for (let i = 0; i < 500; i++) v = g.level(0.05, 0.02);
  assert.ok(v > 0.6 && v < 0.8, String(v));
});

test("silence_and_bad_input_rest", () => {
  for (const r of [0, -1, 1e-7, NaN, Infinity * 0]) assert.equal(fresh(r), 0);
});

test("fast attack, slow release", () => {
  let up = 0, down = 1;
  for (let i = 0; i < 6; i++) { up = smooth(up, 1, 1 / 60); down = smooth(down, 0, 1 / 60); }
  assert.ok(up > 0.9 && down > 0.5);
});

test("tape reads the past", () => {
  const t = new LevelTape(); t.push(0, 0); t.push(0.1, 1);
  assert.equal(t.at(0.05), 0.5); assert.equal(t.at(1), 1); assert.equal(new LevelTape().at(0), 0);
});
