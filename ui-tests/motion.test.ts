import { test } from "node:test";
import assert from "node:assert/strict";
import { Spring, presenceStyle, reducedStep } from "../src/spring.ts";

test("reduced motion closes 90% of the gap within 0.17 s and never overshoots", () => {
  let x = 0; for (let i = 0; i < 10; i++) x = reducedStep(x, 1, 1 / 60);
  assert.ok(x > 0.9 && x <= 1);
});

test("presence_turns_around_mid_exit", () => {
  const p = new Spring(1).to(0); for (let i = 0; i < 6; i++) p.step(1 / 60);
  const mid = p.x; p.to(1); p.step(1 / 60);
  assert.ok(Math.abs(p.x - mid) < 0.05, "no jump");
  const s = presenceStyle(mid, false); assert.ok(s.opacity > 0 && s.scale < 1 && s.blurPx > 0);
  assert.deepEqual(presenceStyle(0.5, true), { opacity: 0.5, scale: 1, blurPx: 0, dy: 0 });
});
