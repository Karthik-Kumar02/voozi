/// <reference types="vite/client" />
// The pill at the bottom of the screen: bars that follow the voice while recording, folding into
// pulsing dots while processing, short notices, and the toasts: "Learned" with Undo, a doubted
// word with Swap.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { drive, enter, onFrame, reduceMotion } from "./motion";
import { AutoGain, LevelTape, smooth } from "./level";
import { Spring, presenceStyle } from "./spring";

type OverlayState = { state: "recording" | "processing" | "warming" | "error" | "notice" | "hidden"; level?: number; message?: string | null };
type LearnEvent = { kind: "added" | "heard_added" | "hint_only" | "promoted"; word: string; heard: string };

// glass-pill on <html> means the pill sits on native glass; without it the pill is solid.
type Glass = { pill: boolean; sidebar: boolean };
const setGlass = (g: Glass) => {
  document.documentElement.classList.toggle("glass-side", g.sidebar);
  document.documentElement.classList.toggle("glass-pill", g.pill);
  requestAnimationFrame(apply); // switch paths on the next frame
};
invoke<Glass>("get_glass").then(setGlass, () => {});
listen<Glass>("glass-changed", ({ payload }) => setGlass(payload));

const pill = document.getElementById("pill")!;
const canvas = document.getElementById("wave") as HTMLCanvasElement;
const said = document.getElementById("said")!; // what VoiceOver reads out
const ctx = canvas.getContext("2d")!;

// Pill geometry in CSS px. recW and thinkW are whole-pill widths; the canvas gets the width minus the padding.
const GEO = { barW: 5, pitch: 10, rest: 4, max: 22, dot: 7, dotPitch: 14, recW: 86, thinkW: 68, h: 40, noticeH: 40 };
const PAD = 16;
const BARS = 5;
const BAR_RGB = [226, 191, 120];
const DOT_RGB = [242, 242, 242];

let hideTimer: number | undefined;
let toastTimer: number | undefined;

// How present the pill is (0 gone, 1 there) and its size. Width and height are the pill's own
// box, which the window follows on the native path.
const presence = new Spring(0, 0.36);
const width = new Spring(GEO.recW, 0.4);
const height = new Spring(GEO.h, 0.4);
const MAXW = 232; // the window is 240 wide: leave 4 px each side

// 0 = bars, 1 = dots.
const morph = new Spring(0, 0.36);
const noop = () => {};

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

const native = () => document.documentElement.classList.contains("glass-pill");

// Native path: one overlay_frame in flight at a time; when it returns, the latest values go out.
let inflight = false;
let pending = false;
function pushFrame() {
  if (!native()) return;
  if (inflight) {
    pending = true;
    return;
  }
  inflight = true;
  const st = presenceStyle(presence.x, reduceMotion.matches);
  invoke("overlay_frame", { width: width.x * st.scale, height: height.x * st.scale, alpha: st.opacity })
    .catch(() => {})
    .finally(() => {
      inflight = false;
      if (pending) {
        pending = false;
        pushFrame();
      }
    });
}

// Paint presence and size. Solid: the pill carries all four values inside the fixed 240 x 80 window.
// Native: the window carries size, scale and alpha; the content only blurs.
function apply() {
  const st = presenceStyle(presence.x, reduceMotion.matches);
  const css = pill.style;
  css.filter = st.blurPx > 0.01 ? `blur(${st.blurPx}px)` : "";
  if (native()) {
    css.width = css.height = css.opacity = css.transform = "";
    pushFrame();
    return;
  }
  css.width = `${width.x}px`;
  css.height = `${height.x}px`;
  css.opacity = st.opacity >= 0.999 ? "" : String(st.opacity);
  css.transform = st.scale === 1 && st.dy === 0 ? "" : `translateY(${st.dy}px) scale(${st.scale})`;
}

// Hide only when presence has settled at 0: a new recording that retargeted it to 1 keeps the pill.
function settled() {
  if (presence.target !== 0) return;
  pill.hidden = true;
  said.textContent = ""; // so the same words are announced again next time
  drawing(false);
  invoke("overlay_interactive", { on: false });
}

function setPresence(to: 0 | 1) {
  if (presence.target === to) return;
  drive(presence.to(to), apply, settled);
}

// Whole-pill size for the content now in it, with the canvas at the width it is folding to.
function measure(fold?: 0 | 1): [number, number] {
  const prevPill = pill.style.width;
  const prevCanvas = canvas.style.width;
  pill.style.width = "max-content";
  if (fold !== undefined) canvas.style.width = `${(fold ? GEO.thinkW : GEO.recW) - 2 * PAD}px`;
  const w = Math.min(pill.offsetWidth, MAXW);
  pill.style.width = prevPill;
  canvas.style.width = prevCanvas;
  return [w, fold === undefined ? GEO.noticeH : GEO.h];
}

// Content is rebuilt around the persistent canvas, which stays put (and keeps folding) when only
// the label changes. A hidden pill materializes; a visible one springs to the new size.
// `fold` is the canvas state (0 bars, 1 dots); leave it out for a text-only pill.
function show(html: string, cls: string, fold?: 0 | 1) {
  window.clearTimeout(hideTimer);
  const wasShown = !pill.hidden;
  pill.className = `pill ${cls}`;
  for (const el of [...pill.children]) if (el !== canvas) el.remove();
  canvas.hidden = fold === undefined;
  pill.insertAdjacentHTML("beforeend", html);
  pill.hidden = false;
  said.textContent = pill.querySelector(".text")?.textContent ?? "";
  drawing(fold !== undefined);
  if (fold !== undefined) drive(morph.to(fold), noop);
  const [w, h] = measure(fold);
  if (wasShown) {
    drive(width.to(w), apply);
    drive(height.to(h), apply);
    for (const child of pill.children) if (child !== canvas) enter(child, 0);
  } else {
    width.snap(w);
    height.snap(h);
    apply();
  }
  setPresence(1);
}

function hideSoon(ms: number) {
  window.clearTimeout(hideTimer);
  hideTimer = window.setTimeout(() => setPresence(0), ms);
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
    show("", "recording", 0);
  }
  window.clearTimeout(hideTimer);
  setPresence(1); // a recording that starts mid-exit turns the pill around
  tape.push(now, gain.level(level, lastLevelAt ? now - lastLevelAt : 0.02));
  lastLevelAt = now;
}

function busy(html: string) {
  if (!live()) morph.snap(1);
  show(html, "busy", 1);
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
    case "notice":
      show(`<span class="text">${escapeHtml(payload.message ?? "")}</span>`, "notice");
      hideSoon(3500);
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
  window.clearTimeout(toastTimer); // the latest toast wins, with its own full time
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

type SwapOffer = { id: number; heard: string; meant: string };

function onSwapOffer({ id, heard, meant }: SwapOffer) {
  window.clearTimeout(toastTimer);
  show(`<span class="text wrap">Heard ${escapeHtml(heard)}. Meant ${escapeHtml(meant)}?</span><button id="swap">Swap</button>`, "toast");
  invoke("overlay_interactive", { on: true });
  const button = document.getElementById("swap") as HTMLButtonElement;
  button.onclick = async () => {
    button.disabled = true;
    window.clearTimeout(toastTimer);
    const done = await invoke<"swapped" | "copied" | "gone">("swap_fix", { id }).catch(() => "gone" as const);
    // A newer recording or toast may own the pill by now.
    if (!button.isConnected) return;
    if (done === "gone") return hideSoon(0);
    const said = done === "swapped" ? "Swapped" : "Copied the fix. Paste it where you want.";
    show(`<span class="text wrap">${said}</span>`, "notice");
    hideSoon(done === "swapped" ? 1200 : 3000);
  };
  toastTimer = window.setTimeout(() => hideSoon(0), 6000);
}

listen<SwapOffer>("swap_offer", ({ payload }) => onSwapOffer(payload));

// Dev only: drive the pill from the browser console at http://localhost:1420/src/overlay.html.
if (import.meta.env.DEV) Object.assign(window, { pill: { state: onState, learned: onLearned, swap: onSwapOffer } });
