import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMics, micOptions } from "../src/mics.ts";

const list = { default: "MacBook Pro Microphone", names: ["MacBook Pro Microphone", "USB Mic"] };

test("system default first, then every mic", () => {
  assert.deepEqual(micOptions(list, null), [
    ["", "System default (MacBook Pro Microphone)"],
    ["MacBook Pro Microphone", "MacBook Pro Microphone"],
    ["USB Mic", "USB Mic"],
  ]);
});

test("duplicate_names_listed_once", () => {
  assert.equal(micOptions({ default: null, names: ["USB Mic", "USB Mic"] }, null).length, 2);
});

test("missing_saved_mic_stays_selected", () => {
  assert.deepEqual(micOptions(list, "iPhone Microphone").at(-1), ["iPhone Microphone", "iPhone Microphone (not connected)"]);
});

test("no default device", () => {
  assert.deepEqual(micOptions({ default: null, names: [] }, null), [["", "System default"]]);
});

test("listing failure falls back to System default", async () => {
  const got = await loadMics(() => Promise.reject("host unavailable"));
  assert.deepEqual(micOptions(got, null), [["", "System default"]]);
  assert.deepEqual(await loadMics(() => Promise.resolve(list)), list);
});
