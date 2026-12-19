/// <reference types="vite/client" />
// The pill at the bottom of the screen: bars that follow the voice while recording, folding into
// pulsing dots while processing, short notices, and the "Learned" toast with Undo.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { SPRING, SPRING_MS, drive, enter, onFrame, reduceMotion } from "./motion";
import { AutoGain, LevelTape, smooth } from "./level";
import { Spring } from "./spring";

type OverlayState = { state: "recording" | "processing" | "warming" | "error" | "hidden"; level?: number; message?: string | null };
type LearnEvent = { kind: "added" | "heard_added" | "hint_only" | "promoted"; word: string; heard: string };

// glass-pill on <html> means the pill sits on native glass; without it the pill is solid.
type Glass = { pill: boolean; sidebar: boolean };
const setGlass = (g: Glass) => {
  document.documentElement.classList.toggle("glass-side", g.sidebar);
  document.documentElement.classList.toggle("glass-pill", g.pill);
};
invoke<Glass>("get_glass").then(setGlass, () => {});
listen<Glass>("glass-changed", ({ payload }) => setGlass(payload));

const pill = document.getElementById("pill")!;
const canvas = document.getElementById("wave") as HTMLCanvasElement;
const ctx = canvas.getContext("2d")!;

// Pill geometry in CSS px. recW and thinkW are whole-pill widths; the canvas gets the width minus the padding.
const GEO = { barW: 5, pitch: 10, rest: 4, max: 22, dot: 7, dotPitch: 14, recW: 86, thinkW: 68, h: 40, noticeH: 40 };
const PAD = 16;
const BARS = 5;
const BAR_RGB = [226, 191, 120];
const DOT_RGB = [242, 242, 242];

let hideTimer: number | undefined;
let toastTimer: number | undefined;
let exit: Animation | undefined;

// 0 = bars, 1 = dots.
const morph = new Spring(0, 0.36);
const noop = () => {};
const fold = (to: 0 | 1) => drive(morph.to(to), noop);

let gain = new AutoGain();
let tape = new LevelTape();
let lastLevelAt = 0;
const heights = new Array<number>(BARS).fill(0);
let stopDraw: (() => void) | undefined;

const mix = (a: number, b: number, k: number) => a + (b - a) * k;
const rgb = (c: number[], k: number, a: number) => `rgba(${c.map((v, i) => Math.round(mix(v, DOT_RGB[i], k))).join(",")},${a})`;

function pillRect(ctx: CanvasRenderingContext2D, cx: number, cy: number, w: number, h: number, color: string) {
  ctx.fillStyle = color;
  ctx.beginPath();
  ctx.roundRect(cx - w / 2, cy - h / 2, w, h, Math.min(w, h) / 2);
  ctx.fill();
}

// One frame: size the canvas to the folding width, ease each bar toward its delayed level, draw bars and dots.
function draw(dt: number) {
  const m = Math.min(1, Math.max(0, morph.x));
  const reduce = reduceMotion.matches;
  const cw = mix(GEO.recW, GEO.thinkW, m) - 2 * PAD;
  const dpr = window.devicePixelRatio || 1;
  const px = Math.round(cw * dpr);
  canvas.style.width = `${cw}px`;
  if (canvas.width !== px || canvas.height !== GEO.h * dpr) {
    canvas.width = px;
    canvas.height = GEO.h * dpr;
  }
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, cw, GEO.h);

  const now = performance.now() / 1000;
  const folding = morph.target === 1;
  const cx = cw / 2;
  const cy = GEO.h / 2;
  for (let i = 0; i < BARS; i++) {
    const d = Math.abs(i - 2);
    // Bars ripple outward: each one listens a little further back in time, and the outer ones are shorter.
    const target = folding ? 0 : tape.at(now - d * 0.05) * (1 - 0.22 * d) * (reduce ? 0.5 : 1);
    heights[i] = smooth(heights[i], target, dt);
    const barH = GEO.rest + (GEO.max - GEO.rest) * heights[i];
    const barX = cx + (i - 2) * GEO.pitch;
    if (reduce) {
      // Crossfade instead of changing shape: bars fade out as the three dots fade in.
      if (m < 1) pillRect(ctx, barX, cy, GEO.barW, barH, rgb(BAR_RGB, 0, 1 - m));
      if (d < 2 && m > 0) pillRect(ctx, cx + (i - 2) * GEO.dotPitch, cy, GEO.dot, GEO.dot, rgb(DOT_RGB, 0, m));
      continue;
    }
    // Outer bars fade and pull in; the inner three slide to the dot pitch and round off into dots.
    const x = mix(barX, cx + Math.sign(i - 2) * GEO.dotPitch * Math.min(d, 1), m);
    let alpha = d === 2 ? 1 - Math.min(1, m / 0.7) : 1;
    if (d < 2) {
      // Once folded the dots pulse, 0.18 of a period apart, eased in so nothing pops at the threshold.
      const amt = Math.min(1, Math.max(0, (m - 0.97) / 0.03));
      const phase = now / 1.1 - (i - 1) * 0.18;
      alpha *= 1 - amt * (0.7 * (0.5 - 0.5 * Math.cos(2 * Math.PI * phase)));
    }
    if (alpha > 0.01) pillRect(ctx, x, cy, mix(GEO.barW, GEO.dot, m), mix(barH, GEO.dot, m), rgb(BAR_RGB, m, alpha));
  }
}

// The loop only runs while the canvas is on screen.
function drawing(on: boolean) {
  if (on && !stopDraw) stopDraw = onFrame(draw);
  else if (!on && stopDraw) {
    stopDraw();
    stopDraw = undefined;
  }
}

// A visible pill morphs to its new width; a hidden one pops in. Content is rebuilt around the
// persistent canvas, which stays put (and keeps folding) when only the label changes.
function show(html: string, cls: string, wave = false) {
  window.clearTimeout(hideTimer);
  exit?.cancel();
  const wasShown = !pill.hidden;
  const from = pill.getBoundingClientRect().width;
  pill.className = `pill ${cls}`;
  for (const el of [...pill.children]) if (el !== canvas) el.remove();
  canvas.hidden = !wave;
  pill.insertAdjacentHTML("beforeend", html);
  pill.hidden = false;
  drawing(wave);
  if (!wasShown) return;
  const to = pill.getBoundingClientRect().width;
  if (from !== to) pill.animate({ width: [`${from}px`, `${to}px`] }, { duration: SPRING_MS, easing: SPRING });
  for (const child of pill.children) if (child !== canvas) enter(child, 0);
}

function hideSoon(ms: number) {
  window.clearTimeout(hideTimer);
  hideTimer = window.setTimeout(() => {
    exit = pill.animate({ opacity: [1, 0], transform: ["none", "scale(0.9)"] }, { duration: 160, easing: "ease-in" });
    exit.onfinish = () => {
      pill.hidden = true;
      drawing(false);
      invoke("overlay_interactive", { on: false });
    };
  }, ms);
}

// The canvas is on screen (recording or thinking), so a change of state should fold rather than jump.
const live = () => !pill.hidden && !canvas.hidden;

// Level updates arrive 50 times a second: feed the tape and let the frame loop draw.
function record(level: number) {
  const now = performance.now() / 1000;
  const fresh = pill.hidden || !pill.classList.contains("recording");
  if (fresh) {
    if (!live()) morph.snap(0);
    gain = new AutoGain();
    tape = new LevelTape();
    heights.fill(0);
    lastLevelAt = 0;
    show("", "recording", true);
  }
  window.clearTimeout(hideTimer);
  exit?.cancel();
  fold(0);
  tape.push(now, gain.level(level, lastLevelAt ? now - lastLevelAt : 0.02));
  lastLevelAt = now;
}

function busy(html: string) {
  if (!live()) morph.snap(1);
  show(html, "busy", true);
  fold(1);
}

function escapeHtml(s: string) {
  return s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
}

function onState(payload: OverlayState) {
  window.clearTimeout(toastTimer);
  switch (payload.state) {
    case "recording":
      record(payload.level ?? 0);
      break;
    case "processing":
      busy("");
      break;
    case "warming":
      busy(`<span class="text">Warming up</span>`);
      break;
    case "error":
      show(`<span class="text">${escapeHtml(payload.message ?? "Something went wrong")}</span>`, "notice");
      hideSoon(2500);
      break;
    case "hidden":
      hideSoon(150);
      break;
  }
}

listen<OverlayState>("overlay-state", ({ payload }) => onState(payload));

function onLearned(payload: { events: LearnEvent[] }) {
  const shown = payload.events.filter((e) => e.kind !== "hint_only");
  if (!shown.length) return;
  const words = [...new Set(shown.map((e) => e.word))].join(", ");
  show(`<span class="text">Learned: ${escapeHtml(words)}</span><button id="undo">Undo</button>`, "toast");
  invoke("overlay_interactive", { on: true });
  document.getElementById("undo")!.onclick = async () => {
    for (const e of shown) await invoke("undo_learn", { event: e });
    show(`<span class="text">Undone</span>`, "notice");
    hideSoon(1200);
  };
  toastTimer = window.setTimeout(() => hideSoon(0), 6000);
}

listen<{ events: LearnEvent[] }>("learned", ({ payload }) => onLearned(payload));

// Dev only: drive the pill from the browser console at http://localhost:1420/src/overlay.html.
if (import.meta.env.DEV) Object.assign(window, { pill: { state: onState, learned: onLearned } });
