// Shared motion: one requestAnimationFrame loop steps every driven spring, and
// only runs while something is driven. Reduced Motion eases opacity only.
import { Spring, reducedStep } from "./spring";

const css = getComputedStyle(document.documentElement);
export const SPRING = css.getPropertyValue("--spring").trim() || "cubic-bezier(0.2, 0.8, 0.2, 1)";
export const SPRING_MS = 550;
export const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");

type Driven = { apply: (x: number) => void; done: Array<() => void> };
const driven = new Map<Spring, Driven>();
const frameFns = new Set<(dt: number) => void>();
let raf = 0;
let last = 0;

function tick(now: number) {
  const dt = Math.min(0.05, Math.max(0, (now - last) / 1000));
  last = now;
  for (const [s, d] of [...driven]) {
    if (reduceMotion.matches) {
      s.x = reducedStep(s.x, s.target, dt);
      s.v = 0;
    } else s.step(dt);
    if (s.settled || (reduceMotion.matches && Math.abs(s.x - s.target) < 0.001)) {
      s.snap(s.target);
      d.apply(s.x);
      driven.delete(s);
      d.done.forEach((f) => f());
    } else d.apply(s.x);
  }
  for (const f of [...frameFns]) f(dt);
  raf = driven.size || frameFns.size ? requestAnimationFrame(tick) : 0;
}

function wake() {
  if (raf) return;
  last = performance.now();
  raf = requestAnimationFrame(tick);
}

/** Step `s` every frame and call apply(x) until it settles. Driving a driven spring replaces its apply. */
export function drive(s: Spring, apply: (x: number) => void, done?: () => void): Spring {
  const d = driven.get(s);
  if (d) {
    d.apply = apply;
    if (done) d.done.push(done);
  } else driven.set(s, { apply, done: done ? [done] : [] });
  wake();
  return s;
}

/** Per-frame callback; returns its remover. The loop sleeps when nothing is driven or listening. */
export function onFrame(fn: (dt: number) => void): () => void {
  frameFns.add(fn);
  wake();
  return () => void frameFns.delete(fn);
}

const pairs = new WeakMap<Element, { o: Spring; y: Spring }>();

/** One opacity spring and one translateY spring per element, at rest (1, 0) when first made. */
export function springsOf(el: Element): { o: Spring; y: Spring } {
  let p = pairs.get(el);
  if (!p) pairs.set(el, (p = { o: new Spring(1), y: new Spring(0) }));
  return p;
}

function paint(el: Element) {
  const { o, y } = springsOf(el);
  const st = (el as HTMLElement).style;
  st.opacity = o.x >= 0.999 ? "" : String(Math.max(0, o.x));
  const sc = collapsing.has(el) ? 1 - 0.02 * (1 - Math.max(0, o.x)) : 1;
  st.transform = Math.abs(y.x) < 0.01 && sc === 1 ? "" : `translateY(${y.x}px) scale(${sc})`;
}

const go = (el: Element, o: number, y: number, done?: () => void) => {
  const p = springsOf(el);
  const apply = () => paint(el);
  p.o.to(o);
  p.y.to(reduceMotion.matches ? 0 : y);
  drive(p.o, apply, done);
  drive(p.y, apply);
};
const collapsing = new WeakSet<Element>();

/** Content arriving: fade up from a few px below. A fresh element starts hidden; one mid-leave turns around. */
export function enter(el: Element | null, dy = 6) {
  if (!el) return;
  if (!pairs.has(el)) {
    const p = springsOf(el);
    p.o.snap(0);
    p.y.snap(reduceMotion.matches ? 0 : dy);
    paint(el);
  }
  collapsing.delete(el);
  go(el, 1, 0);
}

/** Content leaving; resolves when done so the caller can remove or hide it. */
export function leave(el: Element | null, dy = -4): Promise<void> {
  if (!el) return Promise.resolve();
  return new Promise((res) => go(el, 0, dy, res));
}

const key = (el: HTMLElement) => el.dataset.word ?? el.dataset.at;

/** Re-render a list without jumps: rows that stay slide to their new place, new rows fade in. */
export async function flip(root: HTMLElement, render: () => Promise<void>) {
  const rows = () => [...root.querySelectorAll<HTMLElement>("li[data-word], li[data-at]")];
  const before = new Map(rows().map((el) => [key(el), el.getBoundingClientRect().top]));
  await render();
  for (const el of rows()) {
    const top = before.get(key(el));
    if (top === undefined) enter(el, 4);
    else if (!reduceMotion.matches && top !== el.getBoundingClientRect().top) {
      const p = springsOf(el);
      p.y.snap(top - el.getBoundingClientRect().top);
      go(el, p.o.target, 0);
    }
  }
}

/** Collapse a row away before it is deleted: fade and shrink to 0.98; flip then slides the neighbours up. */
export function collapse(el: HTMLElement): Promise<void> {
  collapsing.add(el);
  return leave(el, 0);
}

const switches = new WeakMap<HTMLInputElement, { x: Spring; w: Spring }>();
const presses = new WeakMap<HTMLElement, Spring>();

function switchOf(i: HTMLInputElement) {
  let s = switches.get(i);
  if (!s) switches.set(i, (s = { x: new Spring(i.checked ? 1 : 0, 0.32, 0.9), w: new Spring(14, 0.18, 1) }));
  return s;
}

function paintSwitch(i: HTMLInputElement) {
  const { x, w } = switchOf(i);
  if (x.settled && w.settled) {
    i.style.removeProperty("--x");
    i.style.removeProperty("--w");
  } else {
    i.style.setProperty("--x", String(x.x));
    i.style.setProperty("--w", `${w.x}px`);
  }
}

const sw = (e: Event) => {
  const t = e.target;
  return t instanceof HTMLInputElement && t.type === "checkbox" ? t : null;
};
const btn = (e: Event) => {
  const el = (e.target as Element | null)?.closest?.<HTMLElement>("button:not(:disabled), .filebtn");
  return el && !el.closest(".pill") ? el : null;
};

function setSwitchWidth(i: HTMLInputElement, w: number, response?: number) {
  const s = switchOf(i);
  s.w.to(w, response);
  drive(s.w, () => paintSwitch(i));
}

function setPress(el: HTMLElement, to: number, response: number, damping: number) {
  let s = presses.get(el);
  if (!s) presses.set(el, (s = new Spring(1)));
  s.to(to, response, damping);
  drive(s, (x) => (el.style.transform = x === 1 ? "" : `scale(${x})`));
}

/** Delegated, once per document: switches stretch and spring, buttons dip on press. */
export function wireControls(doc: Document) {
  doc.addEventListener("pointerdown", (e) => {
    const i = sw(e);
    if (i) {
      if (!reduceMotion.matches) setSwitchWidth(i, 18, 0.18);
      return;
    }
    const b = btn(e);
    if (b && !reduceMotion.matches) setPress(b, 0.97, 0.1, 1);
  });
  doc.addEventListener("change", (e) => {
    const i = sw(e);
    if (!i) return;
    const s = switchOf(i);
    if (s.x.settled) s.x.snap(i.checked ? 0 : 1); // the element may have been set in code since
    s.x.to(i.checked ? 1 : 0);
    drive(s.x, () => paintSwitch(i));
  });
  for (const type of ["pointerup", "pointerleave", "pointercancel"]) {
    // pointerleave does not bubble: capture it so delegation still sees it.
    doc.addEventListener(
      type,
      (e) => {
        const i = sw(e);
        if (i) return setSwitchWidth(i, 14, 0.3);
        const b = btn(e);
        if (b && presses.has(b)) setPress(b, 1, 0.3, 0.75);
      },
      true,
    );
  }
}
