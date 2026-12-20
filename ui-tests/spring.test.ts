import { test } from "node:test";
import assert from "node:assert/strict";
import { Spring } from "../src/spring.ts";

const run = (s: Spring, secs: number, f?: (s: Spring) => void) => { for (let i = 0; i < secs * 60; i++) { s.step(1 / 60); f?.(s); } };

test("spring settles on target without overshoot at damping 1", () => {
  const s = new Spring(0).to(1); let max = 0;
  run(s, 2, (s) => (max = Math.max(max, s.x)));
  assert.ok(s.settled); assert.ok(Math.abs(s.x - 1) < 0.001); assert.ok(max <= 1 + 1e-6);
});

test("spring_retarget_keeps_position_and_velocity", () => {
  const s = new Spring(0).to(1); run(s, 0.1);
  const { x, v } = s; s.to(-1);
  assert.equal(s.x, x); assert.equal(s.v, v);
  s.step(1 / 60);
  assert.ok(Math.abs(s.x - x) < 0.2, "moves on from where it was, never snaps toward -1");
});

test("switch damping 0.9 overshoots a little, under 5%", () => {
  const s = new Spring(0, 0.32, 0.9).to(1); let max = 0;
  run(s, 2, (s) => (max = Math.max(max, s.x)));
  assert.ok(max > 1 && max < 1.05); assert.ok(s.settled);
});

test("response sets the pace: 0.35 s spring is past halfway at 0.2 s", () => {
  const s = new Spring(0).to(1); run(s, 0.2); assert.ok(s.x > 0.5 && s.x < 1);
});
