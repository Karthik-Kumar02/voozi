import { test } from "node:test";
import assert from "node:assert/strict";
import { addRule, recentApps, removeRule, serially, sortedRules, type Profile } from "../src/punctuation.ts";

const rules = { Slack: "casual", Messages: "casual" } as const;

test("rules sort by name", () => {
  assert.deepEqual(sortedRules({ slack: "casual", Mail: "textbook" }), [["Mail", "textbook"], ["slack", "casual"]]);
});

test("add replaces a rule that differs only in case", () => {
  assert.deepEqual(addRule(rules, " slack ", "textbook"), { slack: "textbook", Messages: "casual" });
  assert.deepEqual(addRule(rules, "  ", "textbook"), rules);
  assert.deepEqual(addRule({}, "Mail", "textbook"), { Mail: "textbook" });
});

test("remove leaves the input alone", () => {
  const r = { ...rules };
  assert.deepEqual(removeRule(r, "Slack"), { Messages: "casual" });
  assert.deepEqual(r, rules);
});

test("recent apps skip blanks, duplicates and apps with a rule", () => {
  const items = [{ app: "Mail" }, { app: null }, { app: "slack" }, { app: "Notes" }, { app: "Mail" }, { app: "" }];
  assert.deepEqual(recentApps(items, rules), ["Mail", "Notes"]);
  assert.equal(recentApps(Array.from({ length: 20 }, (_, i) => ({ app: `App ${i}` })), {}).length, 8);
});

test("two quick changes both land, and a failed one does not block the next", async () => {
  const queued = serially();
  let stored: Record<string, Profile> = { ...rules };
  const save = (edit: (r: typeof stored) => typeof stored) =>
    queued(async () => {
      const cur = stored; // read, then write later, as get_settings and set_settings do
      await new Promise((r) => setTimeout(r, 1));
      stored = edit(cur);
    });
  const failed = queued(() => Promise.reject(new Error("no")));
  await Promise.all([assert.rejects(failed), save((r) => removeRule(r, "Slack")), save((r) => addRule(r, "Mail", "textbook"))]);
  assert.deepEqual(stored, { Messages: "casual", Mail: "textbook" });
});

test("invisible direction marks do not make two apps of one", () => {
  const items = [{ app: "\u200eWhatsApp" }, { app: "\u2067Mail\u2069" }, { app: "Mail" }];
  assert.deepEqual(recentApps(items, { WhatsApp: "casual" }), ["Mail"]);
  assert.deepEqual(addRule({ WhatsApp: "casual" }, "\u200ewhatsapp", "textbook"), { whatsapp: "textbook" });
});
