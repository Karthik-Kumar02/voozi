// Fails on old purple or champagne values and on low contrast in src/style.css.
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");
const lines = css.split("\n");
const fails = [];

const banned = [
  "#1d1926", "#6b6577", "6b6577", "#17151c", "#211e27", "#a9a2b6", "a9a2b6", "#3a2f4c", "#f2eef8", "#1b1424",
  "#f7f5f1", "#423d52", "#d6d0e2", "#1e1b24", "#2c2833", "#ece8e1", "#c9a25b", "#fcf0cf", "#f3dfab", "#b3843f",
  "#e6c582", "#f1dca6", "#e8c98a", "#f6f1e7", "rgba(30, 24, 40", "rgba(22, 18, 30", "rgba(30, 20, 50",
  "rgba(246, 241, 233", "rgba(30, 27, 36",
];

lines.forEach((line, i) => {
  const l = line.toLowerCase();
  for (const b of banned) if (l.includes(b)) fails.push(`purple or old gold: ${b} on line ${i + 1}`);
});

// Block starting at the first `:root {` at or after `from`, up to its closing brace.
const rootBlock = (from) => {
  const at = css.indexOf(":root {", from);
  return css.slice(at, css.indexOf("}", at));
};
const tokens = (block) => Object.fromEntries([...block.matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
const lum = (hex) => {
  const c = [1, 3, 5].map((k) => parseInt(hex.slice(k, k + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
};
const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };

const themes = { light: tokens(rootBlock(0)), dark: tokens(rootBlock(css.indexOf("@media (prefers-color-scheme: dark)"))) };
const min = { fg: 4.5, muted: 4.5, "gold-text": 4.5, gold: 3.0 };
for (const [theme, t] of Object.entries(themes)) {
  for (const bg of ["content", "card"]) for (const [tok, need] of Object.entries(min)) {
    const fg = t[tok], back = t[bg];
    if (!/^#[0-9a-f]{6}$/i.test(fg ?? "") || !/^#[0-9a-f]{6}$/i.test(back ?? "")) { fails.push(`contrast ${tok} on ${bg} (${theme}): unreadable value`); continue; }
    const r = ratio(fg, back);
    if (r < need) fails.push(`contrast ${tok} on ${bg} (${theme}): ${r.toFixed(2)}`);
  }
}

if (fails.length) { console.log(fails.join("\n")); process.exit(1); }
