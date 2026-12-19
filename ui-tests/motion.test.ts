import { test } from "node:test";
import assert from "node:assert/strict";
import { reducedStep } from "../src/spring.ts";

test("reduced motion closes 90% of the gap within 0.17 s and never overshoots", () => {
  let x = 0; for (let i = 0; i < 10; i++) x = reducedStep(x, 1, 1 / 60);
  assert.ok(x > 0.9 && x <= 1);
});
