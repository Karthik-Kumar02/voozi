// Settings, Dictionary and History pages behind a sidebar. No framework: each tab re-renders
// itself from the backend after every change.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { collapse, drive, enter, flip, leave, reduceMotion, springsOf, wireControls } from "./motion";
import { Spring } from "./spring";
import { type MicList, loadMics, micOptions } from "./mics";
import { type Profile, PROFILES, addRule, recentApps, removeRule, serially, sortedRules } from "./punctuation";
import { GLOBE_WARNING, type ModelsStatus, gb, progressBar, startOnboarding } from "./onboarding";

export type Settings = {
  version: number;
  language: "english" | "hindi" | "hinglish" | "auto";
  provider: "local" | "gemini_free" | "gemini_paid" | "haiku";
  hotkey: string;
  learn_from_corrections: boolean;
  keep_history: boolean;
  whisper_model: string;
  local_engine: "bundled" | "ollama";
  speed: "best" | "fast" | null;
  builtin_offer_done: boolean;
  mic: string | null;
  punctuation: Profile;
  punctuation_apps: Record<string, Profile>;
};
type Entry = {
  word: string;
  heard_as: string[];
  hint_only: string[];
  replace_with: string | null;
  source: "manual" | "learned";
  starred: boolean;
  uses: number;
};
type HistoryItem = { at_ms: number; raw: string; cleaned: string; final_text: string | null; app: string | null };
type LearnEvent = { kind: string; word: string; heard: string };

export const isMac = navigator.userAgent.includes("Mac");
// The sidebar material and the pill glass follow the backend's `glass-changed`; the sidebar
// material is on from the first paint on a Mac so it never flashes solid.
type Glass = { pill: boolean; sidebar: boolean };
const setGlass = (g: Glass) => {
  document.documentElement.classList.toggle("glass-side", g.sidebar);
  document.documentElement.classList.toggle("glass-pill", g.pill);
};
if (isMac) document.documentElement.classList.add("glass-side");
invoke<Glass>("get_glass").then(setGlass, () => {});
listen<Glass>("glass-changed", ({ payload }) => setGlass(payload));
export const HOTKEYS: [string, string][] = [
  ["Fn", "Fn (Globe)"],
  ["RightAlt", "Right Option"],
  ["RightCmd", "Right Command"],
  ["RightCtrl", "Right Control"],
  ["F13", "F13"],
];
export const keyLabel = (k: string) => HOTKEYS.find(([v]) => v === k)?.[1] ?? k;
export const LANGUAGES: [Settings["language"], string][] = [
  ["auto", "Auto (English stays English, Hindi as Hinglish)"],
  ["english", "English"],
  ["hindi", "Hindi (Devanagari)"],
  ["hinglish", "Hinglish (Roman script)"],
];
type EngineStatus = { state: "starting" | "builtin" | "backup" | "paused"; reason?: string };
// "ollama" is the picker's name for provider "local" with local_engine "ollama".
type Choice = Settings["provider"] | "ollama";
const PROVIDERS: [Choice, string][] = [
  ["local", "Local (built in)"],
  ["ollama", "Ollama (advanced)"],
  ["gemini_free", "Gemini free tier (Free, may be slow or skip cleanup when busy)"],
  ["gemini_paid", "Gemini paid"],
  ["haiku", "Claude Haiku"],
];
const MODELS: [string, string][] = [
  ["ggml-large-v3-turbo-q8_0.bin", "Best accuracy (about 0.9 GB)"],
  ["ggml-small-q8_0.bin", "Smaller and faster (about 0.25 GB)"],
];

export function esc(s: string) {
  return s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
}

export function options<T extends string>(list: [T, string][], selected: T) {
  return list.map(([v, label]) => `<option value="${esc(v)}" ${v === selected ? "selected" : ""}>${esc(label)}</option>`).join("");
}

const app = document.getElementById("app")!;
const tabs = ["Settings", "Dictionary", "History"] as const;
type Tab = (typeof tabs)[number];
let current: Tab = "Settings";

function flash(el: HTMLElement | null, text: string, bad = false) {
  if (!el) return;
  el.textContent = text;
  el.className = bad ? "status bad" : "status";
  enter(el, 2);
}

const choice = (s: Settings): Choice => (s.provider === "local" && s.local_engine === "ollama" ? "ollama" : s.provider);

const ENGINE_LINE: Record<EngineStatus["state"], string> = {
  starting: "Starting engine...",
  builtin: "Running: built-in engine",
  backup: "Running: backup engine",
  paused: "Cleanup paused, typing raw text",
};

// Status line for the built-in engine. Filled in after the page shows, since
// the first models_status may hash the model files for a few seconds.
async function renderEngine(box: HTMLElement, status: HTMLElement | null, rerender: () => void) {
  const m = await invoke<ModelsStatus>("models_status");
  if (!box.isConnected) return;
  box.innerHTML = `<div class="eline"><p class="status" id="st"></p></div>`;
  const line = box.querySelector<HTMLElement>("#st")!;
  const eline = box.querySelector<HTMLElement>(".eline")!;
  // Runs a download with the shared progress bar; the current engine keeps answering meanwhile.
  const download = async (run: () => Promise<unknown>) => {
    eline.querySelectorAll("button").forEach((b) => (b.disabled = true));
    const stop = await progressBar(eline, "all");
    try {
      await run();
      flash(status, "Saved");
      rerender();
    } catch (e) {
      flash(status, String(e), true);
      eline.querySelectorAll("button").forEach((b) => (b.disabled = false));
    } finally {
      stop();
      eline.querySelectorAll(".progress, #pct").forEach((el) => el.remove());
    }
  };
  if (!m.engine_ready) {
    line.innerHTML = `Built-in model not downloaded <button>Download (${gb(m.bytes_needed)} GB)</button>`;
    line.querySelector("button")!.addEventListener("click", () => download(() => invoke("download_models")));
    return;
  }
  let shown = "";
  const tick = async () => {
    if (!line.isConnected) return clearInterval(timer);
    const st = await invoke<EngineStatus>("engine_status");
    if (st.state !== shown) {
      shown = st.state;
      line.innerHTML = ENGINE_LINE[st.state] + (st.state === "backup" || st.state === "paused" ? ` <button>Retry</button>` : "");
      line.querySelector("button")?.addEventListener("click", async () => {
        shown = "";
        line.textContent = ENGINE_LINE.starting;
        await invoke("retry_engine");
        tick();
      });
    }
  };
  const timer = setInterval(tick, 2000);
  tick();
}

// 0.1.5 upgraders on Ollama: switch silently when the built-in model is already on disk,
// otherwise offer it once in a banner above the page.
async function offerBuiltin() {
  const s = await invoke<Settings>("get_settings");
  if (s.builtin_offer_done || choice(s) !== "ollama") return;
  const banner = document.getElementById("banner")!;
  const switched = async () => {
    if (!(await invoke<boolean>("try_builtin_switch"))) return false;
    banner.innerHTML = `<p class="status">Now using the built-in engine (2x faster)</p>`;
    enter(banner, 4);
    // The window may still be hidden in the tray: the note stays 6 s after it is first seen.
    const hide = () =>
      setTimeout(async () => {
        await leave(banner);
        banner.innerHTML = "";
      }, 6000);
    document.hasFocus() ? hide() : window.addEventListener("focus", hide, { once: true });
    const panel = document.getElementById("panel");
    if (panel && current === "Settings") renderSettings(panel);
    return true;
  };
  if (await switched()) return;
  const m = await invoke<ModelsStatus>("models_status");
  if (m.engine_ready) return; // Ready but would not start: stay on Ollama.
  banner.innerHTML = `
    <div class="card banner">
      <p>New built-in engine: 2x faster, uses less memory, no Ollama needed.</p>
      <div class="row"><button class="primary" id="bdl">Download (${gb(m.bytes_needed)} GB)</button><button id="bno">Not now</button></div>
      <p class="status" id="bst" hidden></p>
    </div>`;
  enter(banner, 4);
  const card = banner.querySelector<HTMLElement>(".banner")!;
  const btns = [...card.querySelectorAll("button")];
  const close = async () => {
    await leave(banner);
    banner.innerHTML = "";
  };
  card.querySelector("#bno")!.addEventListener("click", async () => {
    await invoke("dismiss_builtin_offer");
    close();
  });
  card.querySelector("#bdl")!.addEventListener("click", async () => {
    const st = card.querySelector<HTMLElement>("#bst")!;
    st.hidden = true;
    btns.forEach((b) => (b.disabled = true));
    const stop = await progressBar(card, "all");
    try {
      await invoke("download_models");
      if (!(await switched())) close(); // The test cleanup failed: stay on Ollama, quietly.
    } catch (e) {
      st.hidden = false;
      flash(st, String(e), true);
      btns.forEach((b) => (b.disabled = false));
    } finally {
      stop();
      card.querySelectorAll(".progress, #pct").forEach((el) => el.remove());
    }
  });
}

// Settings writes, one at a time. Module-wide, because a re-render makes a new `save`.
const queued = serially();
type Patch = Partial<Settings> | ((cur: Settings) => Partial<Settings>);

// The Punctuation group. It redraws on its own, so editing a rule leaves the rest of the page alone.
async function renderPunctuation(box: HTMLElement, save: (patch: Patch) => Promise<void>) {
  // Queued behind any pending save, so the list never shows a rule that is on its way out.
  const [s, history] = await queued(() => Promise.all([invoke<Settings>("get_settings"), invoke<HistoryItem[]>("list_history")]));
  const rules = s.punctuation_apps;
  const short = PROFILES.map(([p, label]): [Profile, string] => [p, label.split(" ")[0]]); // the default row explains the styles
  const newStyle = (d: Profile): Profile => (d === "casual" ? "natural" : "casual");
  const row = ([name, profile]: [string, Profile]) =>
    `<div class="r" data-app="${esc(name)}"><span class="grow">${esc(name)}</span><select aria-label="Style for ${esc(name)}">${options(short, profile)}</select><button aria-label="Remove rule for ${esc(name)}">Remove</button></div>`;
  box.innerHTML = `
    <h2 class="grp">Punctuation</h2>
    <div class="card">
      <label class="r"><span>Default style<small>Used in every app without its own rule.</small></span><select id="punct-default">${options(PROFILES, s.punctuation)}</select></label>
    </div>
    <h2 class="grp">App rules</h2>
    <div class="card">
      ${sortedRules(rules).map(row).join("") || `<div class="r muted">No app rules. Every app uses the default style.</div>`}
      <form class="r">
        <input class="grow" id="punct-app" list="punct-recent" placeholder="App name" aria-label="App name" autocomplete="off" spellcheck="false">
        <datalist id="punct-recent">${recentApps(history, rules).map((a) => `<option value="${esc(a)}"></option>`).join("")}</datalist>
        <select id="punct-new" aria-label="Style for the new rule">${options(short, newStyle(s.punctuation))}</select>
        <button>Add app</button>
      </form>
    </div>
    <p class="status">A browser counts as one app: its rule applies to every website.</p>`;
  const input = box.querySelector<HTMLInputElement>("#punct-app")!;
  const added = box.querySelector<HTMLSelectElement>("#punct-new")!;
  box.querySelector<HTMLSelectElement>("#punct-default")!.addEventListener("change", (e) => {
    const punctuation = (e.target as HTMLSelectElement).value as Profile;
    added.value = newStyle(punctuation);
    save({ punctuation });
  });
  box.querySelectorAll<HTMLElement>("[data-app]").forEach((el) => {
    const name = el.dataset.app!;
    el.querySelector("select")!.addEventListener("change", (e) => {
      const profile = (e.target as HTMLSelectElement).value as Profile;
      save((cur) => ({ punctuation_apps: addRule(cur.punctuation_apps, name, profile) }));
    });
    el.querySelector("button")!.addEventListener("click", async () => {
      const gone = collapse(el);
      await save((cur) => ({ punctuation_apps: removeRule(cur.punctuation_apps, name) }));
      await gone;
      await renderPunctuation(box, save);
      box.querySelector<HTMLInputElement>("#punct-app")!.focus({ preventScroll: true });
    });
  });
  box.querySelector("form")!.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const name = input.value.trim();
    if (!name) return;
    const profile = added.value as Profile;
    input.value = ""; // a second Enter before the redraw adds nothing
    await save((cur) => ({ punctuation_apps: addRule(cur.punctuation_apps, name, profile) }));
    await renderPunctuation(box, save);
    enter(box.querySelector(`[data-app="${CSS.escape(name)}"]`));
    box.querySelector<HTMLInputElement>("#punct-app")!.focus();
  });
}

function keyProvider(p: Settings["provider"]) {
  return p === "haiku" ? "anthropic" : p === "local" ? null : "gemini";
}

async function renderSettings(root: HTMLElement) {
  const [s, mics] = await Promise.all([invoke<Settings>("get_settings"), loadMics(() => invoke<MicList>("list_mics"))]);
  const kp = keyProvider(s.provider);
  const hasKey = kp ? await invoke<boolean>("has_api_key", { provider: kp }) : false;
  const hint = kp ? "Only your transcript and dictionary words are sent to this provider." : "Everything stays on this computer.";
  root.innerHTML = `
    <h2 class="grp">Dictation</h2>
    <div class="card">
      <label class="r"><span>Dictation key</span><select id="hotkey">${options(HOTKEYS, s.hotkey)}</select></label>
      <label class="r"><span>Language</span><select id="language">${options(LANGUAGES, s.language)}</select></label>
      <label class="r"><span>Microphone</span><select id="mic">${options(micOptions(mics, s.mic), s.mic ?? "")}</select></label>
    </div>
    <p id="globe" class="status bad"></p>
    <div id="punct"></div>
    <h2 class="grp">Engine</h2>
    <div class="card">
      <label class="r"><span>Cleanup engine<small>${hint}</small></span><select id="provider">${options(PROVIDERS, choice(s))}</select></label>
      ${choice(s) === "local" ? `<div id="eng"></div>` : ""}
      ${
        kp
          ? `<div class="r"><label for="apikey">${kp === "gemini" ? "Gemini" : "Anthropic"} API key</label>
               <span class="inline"><input id="apikey" type="password" autocomplete="off" placeholder="${hasKey ? "Saved in your system keychain" : "Paste your key"}">
               <button id="savekey">Save key</button></span></div>`
          : ""
      }
      <label class="r"><span>Speech model</span><select id="model">${options(MODELS, s.whisper_model)}</select></label>
      <div id="dl"></div>
    </div>
    <h2 class="grp">Learning and privacy</h2>
    <div class="card">
      <label class="r"><span>Learn from my corrections</span><input id="learn" type="checkbox" role="switch" ${s.learn_from_corrections ? "checked" : ""}></label>
      <label class="r"><span>Keep history</span><input id="keep" type="checkbox" role="switch" ${s.keep_history ? "checked" : ""}></label>
    </div>
    <p id="status" class="status"></p>`;
  const status = root.querySelector<HTMLElement>("#status");
  const save = (change: Patch, rerender = false) =>
    queued(async () => {
      try {
        // Fresh copy: the banner, the Speed switch and the silent switch also change settings.
        const cur = await invoke<Settings>("get_settings");
        const patch = typeof change === "function" ? change(cur) : change;
        await invoke("set_settings", { settings: { ...cur, ...patch } });
        Object.assign(s, patch);
        flash(status, "Saved");
        if (rerender) renderSettings(root);
      } catch (e) {
        flash(status, String(e), true);
      }
    });
  const val = (id: string) => root.querySelector<HTMLSelectElement>(id)!.value;
  root.querySelector("#language")!.addEventListener("change", () => save({ language: val("#language") as Settings["language"] }));
  root.querySelector("#mic")!.addEventListener("change", () => save({ mic: val("#mic") || null }));
  root.querySelector("#provider")!.addEventListener("change", async () => {
    const v = val("#provider") as Choice;
    await save(v === "ollama" ? { provider: "local", local_engine: "ollama" } : v === "local" ? { provider: "local", local_engine: "bundled" } : { provider: v }, true);
    // Cloud and Ollama users have no helper running yet.
    if (choice(s) === "local") invoke("retry_engine");
  });
  const eng = root.querySelector<HTMLElement>("#eng");
  if (eng) renderEngine(eng, status, () => renderSettings(root));
  const globe = async () => {
    const el = root.querySelector<HTMLElement>("#globe")!;
    el.innerHTML = (await invoke<boolean>("globe_key_warning")) ? GLOBE_WARNING : "";
    el.querySelector("button")?.addEventListener("click", () => invoke("open_settings_pane", { pane: "keyboard" }));
  };
  globe();
  root.querySelector("#hotkey")!.addEventListener("change", async () => {
    await save({ hotkey: val("#hotkey") });
    globe();
    showHotkey();
  });
  // A model that is not on disk yet is downloaded before it is selected.
  root.querySelector("#model")!.addEventListener("change", async () => {
    const name = val("#model");
    const select = root.querySelector<HTMLSelectElement>("#model")!;
    if (!(await invoke<boolean>("whisper_ready", { name }))) {
      const box = root.querySelector<HTMLElement>("#dl")!;
      box.innerHTML = `<div class="progress"><div></div></div>`;
      const bar = box.querySelector<HTMLElement>(".progress > div")!;
      select.disabled = true;
      const stop = await listen<{ kind: string; done: number; total: number }>("setup-progress", ({ payload }) => {
        if (payload.kind === "whisper" && payload.total) bar.style.width = `${(100 * payload.done) / payload.total}%`;
      });
      try {
        await invoke("download_whisper", { name });
      } catch (e) {
        flash(status, String(e), true);
        select.value = s.whisper_model;
        return;
      } finally {
        stop();
        box.innerHTML = "";
        select.disabled = false;
      }
    }
    save({ whisper_model: name });
  });
  root.querySelector("#learn")!.addEventListener("change", (e) => save({ learn_from_corrections: (e.target as HTMLInputElement).checked }));
  root.querySelector("#keep")!.addEventListener("change", (e) => save({ keep_history: (e.target as HTMLInputElement).checked }));
  root.querySelector("#savekey")?.addEventListener("click", async () => {
    const input = root.querySelector<HTMLInputElement>("#apikey")!;
    try {
      await invoke("set_api_key", { provider: kp, key: input.value });
      input.value = "";
      flash(status, "Key saved in your system keychain");
    } catch (e) {
      flash(status, String(e), true);
    }
  });
  // Last, and awaited, so the page fades in whole.
  await renderPunctuation(root.querySelector<HTMLElement>("#punct")!, save);
}

async function renderDictionary(root: HTMLElement) {
  const entries = await invoke<Entry[]>("list_dictionary");
  const recent = await invoke<LearnEvent[]>("recent_learned");
  entries.sort((a, b) => Number(b.starred) - Number(a.starred) || a.word.localeCompare(b.word));
  const row = (e: Entry) => {
    const heard = e.heard_as.length ? `heard as ${e.heard_as.map(esc).join(", ")}` : "";
    const hints = e.hint_only.length ? ` <span class="muted">(hint only: ${e.hint_only.map(esc).join(", ")})</span>` : "";
    const from = e.source === "learned" && e.heard_as.length + e.hint_only.length ? `Learned from: ${esc([...e.heard_as, ...e.hint_only][0])}` : "";
    const swap = e.replace_with ? `inserts "${esc(e.replace_with)}"` : "";
    return `<li data-word="${esc(e.word)}">
      <button class="star ${e.starred ? "on" : ""}" title="Star: always sent first">${e.starred ? "★" : "☆"}</button>
      <div class="grow"><strong>${esc(e.word)}</strong> <span class="muted">${[swap, heard].filter(Boolean).join(" · ")}</span>${hints}
      ${from ? `<div class="from">${from}</div>` : ""}</div>
      <button class="del">Delete</button></li>`;
  };
  root.innerHTML = `
    <form id="add" class="card addform">
      <input name="word" placeholder="Word, spelled right" required>
      <input name="heard" placeholder="Heard as (comma separated)">
      <input name="replace" placeholder="Or insert this text instead">
      <button>Add</button>
    </form>
    <p id="status" class="status"></p>
    ${
      recent.length
        ? `<h2 class="grp">Recently learned</h2>
           <ul class="card list" id="recent">${recent
             .map((e, i) => `<li data-i="${i}"><div class="grow"><strong>${esc(e.word)}</strong> <span class="muted">heard as ${esc(e.heard)}</span></div><button class="undo">Undo</button></li>`)
             .join("")}</ul>
           <h2 class="grp">All words</h2>`
        : ""
    }
    <ul class="card list">${entries.map(row).join("") || `<li class="muted">No words yet. Correct a word after dictating, or add one here.</li>`}</ul>
    <div class="row">
      <label class="filebtn">Import JSON<input id="import" type="file" accept="application/json,.json" hidden></label>
      <button id="export">Copy dictionary as JSON</button>
    </div>`;
  const status = root.querySelector<HTMLElement>("#status");
  root.querySelector<HTMLFormElement>("#add")!.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const f = new FormData(ev.target as HTMLFormElement);
    try {
      await invoke("upsert_entry", {
        word: String(f.get("word")),
        heardAs: String(f.get("heard") ?? "").split(","),
        replaceWith: String(f.get("replace") ?? "") || null,
      });
      flip(root, () => renderDictionary(root));
    } catch (e) {
      flash(status, String(e), true);
    }
  });
  root.querySelectorAll<HTMLLIElement>("#recent li").forEach((li) => {
    li.querySelector(".undo")!.addEventListener("click", async () => {
      await collapse(li);
      await invoke("undo_learn", { event: recent[Number(li.dataset.i)] });
      flip(root, () => renderDictionary(root));
    });
  });
  root.querySelectorAll<HTMLLIElement>("li[data-word]").forEach((li) => {
    const word = li.dataset.word!;
    const entry = entries.find((e) => e.word === word)!;
    li.querySelector(".star")!.addEventListener("click", async () => {
      await invoke("star_entry", { word, starred: !entry.starred });
      await flip(root, () => renderDictionary(root));
      root.querySelector(`li[data-word="${CSS.escape(word)}"] .star`)?.animate({ transform: ["scale(1)", "scale(1.35)", "scale(1)"] }, { duration: 320 });
    });
    li.querySelector(".del")!.addEventListener("click", async () => {
      await collapse(li);
      await invoke("delete_entry", { word });
      flip(root, () => renderDictionary(root));
    });
  });
  root.querySelector<HTMLInputElement>("#import")!.addEventListener("change", async (ev) => {
    const file = (ev.target as HTMLInputElement).files?.[0];
    if (!file) return;
    try {
      const n = await invoke<number>("import_dictionary", { json: await file.text() });
      await flip(root, () => renderDictionary(root));
      flash(root.querySelector("#status"), `Imported ${n} new word${n === 1 ? "" : "s"}`);
    } catch (e) {
      flash(status, String(e), true);
    }
  });
  root.querySelector("#export")!.addEventListener("click", async () => {
    await navigator.clipboard.writeText(await invoke<string>("export_dictionary"));
    flash(status, "Dictionary JSON copied to the clipboard");
  });
}

async function renderHistory(root: HTMLElement) {
  const items = await invoke<HistoryItem[]>("list_history");
  const row = (h: HistoryItem) => {
    const when = new Date(h.at_ms).toLocaleString();
    const text = h.final_text ?? h.cleaned;
    return `<li data-at="${h.at_ms}"><div class="grow">
      <div class="muted">${esc(when)}${h.app ? ` · ${esc(h.app)}` : ""}</div>
      <div>${esc(text)}</div>
      ${h.raw !== text ? `<div class="muted small">Heard: ${esc(h.raw)}</div>` : ""}
      <form class="fix" hidden><input name="wrong" placeholder="Wrong word"><input name="right" placeholder="Right word"><button>Learn</button></form>
      </div>
      <div class="actions"><button class="copy">Copy</button><button class="again">Re-insert</button><button class="fixbtn">Fix a word</button></div></li>`;
  };
  root.innerHTML = `
    <p id="status" class="status"></p>
    <ul class="card list">${items.map(row).join("") || `<li class="muted">Nothing yet. Your last 100 dictations show up here (text only, never audio).</li>`}</ul>
    ${items.length ? `<div class="row"><button id="clear">Clear history</button></div>` : ""}`;
  const status = root.querySelector<HTMLElement>("#status");
  root.querySelectorAll<HTMLLIElement>("li[data-at]").forEach((li) => {
    const item = items.find((h) => String(h.at_ms) === li.dataset.at)!;
    const text = item.final_text ?? item.cleaned;
    li.querySelector(".copy")!.addEventListener("click", async () => {
      await navigator.clipboard.writeText(text);
      flash(status, "Copied");
    });
    li.querySelector(".again")!.addEventListener("click", () => invoke("reinsert", { text }));
    const form = li.querySelector<HTMLFormElement>(".fix")!;
    li.querySelector(".fixbtn")!.addEventListener("click", async () => {
      if (form.hidden) {
        form.hidden = false;
        enter(form, -4);
        form.querySelector("input")!.focus();
      } else {
        await leave(form);
        form.hidden = true;
      }
    });
    form.addEventListener("submit", async (ev) => {
      ev.preventDefault();
      const f = new FormData(form);
      try {
        const events = await invoke<LearnEvent[]>("fix_word_cmd", { atMs: item.at_ms, wrong: f.get("wrong"), right: f.get("right") });
        await leave(form);
        form.hidden = true;
        flash(status, events.length ? `Learned: ${events.map((e) => e.word).join(", ")}` : "Nothing to learn from that change", !events.length);
      } catch (e) {
        flash(status, String(e), true);
      }
    });
  });
  root.querySelector("#clear")?.addEventListener("click", async () => {
    await leave(root.querySelector(".list"));
    await invoke("clear_history");
    await renderHistory(root);
    enter(root.querySelector(".list"));
  });
}

const renderers: Record<Tab, (root: HTMLElement) => Promise<void>> = {
  Settings: renderSettings,
  Dictionary: renderDictionary,
  History: renderHistory,
};

// 16 px line icons for the sidebar.
const ICONS: Record<Tab, string> = {
  Settings: `<path d="M2 4h7M12 4h2M2 12h2M7 12h7"/><circle cx="10.5" cy="4" r="1.5"/><circle cx="5.5" cy="12" r="1.5"/>`,
  Dictionary: `<path d="M3 2.5h8.5a1.5 1.5 0 0 1 1.5 1.5v9.5H4.5A1.5 1.5 0 0 1 3 12z"/><path d="M3 12a1.5 1.5 0 0 1 1.5-1.5H13"/>`,
  History: `<circle cx="8" cy="8" r="5.75"/><path d="M8 5v3l2 1.5"/>`,
};

async function showHotkey() {
  const el = document.getElementById("hk");
  if (el) el.textContent = keyLabel((await invoke<Settings>("get_settings")).hotkey);
}

export function renderApp() {
  app.innerHTML = `
    <aside class="sidebar" data-tauri-drag-region>
      <div class="brand" data-tauri-drag-region>Voozi</div>
      <nav><span class="indicator" aria-hidden="true"></span>${tabs
        .map(
          (t) =>
            `<button class="tab ${t === current ? "active" : ""}" data-tab="${t}" ${t === current ? 'aria-current="page"' : ""}><svg viewBox="0 0 16 16" aria-hidden="true">${ICONS[t]}</svg>${t}</button>`,
        )
        .join("")}</nav>
      <p class="foot" data-tauri-drag-region>Hold <kbd id="hk"></kbd> to dictate<em>Words that learn you.</em></p>
    </aside>
    <main><div class="page">
      <header data-tauri-drag-region><h1>${current}</h1></header>
      <div id="banner"></div>
      <div id="panel"></div>
    </div></main>`;
  showHotkey();
  app.querySelectorAll<HTMLButtonElement>(".tab").forEach((b) => b.addEventListener("click", () => switchTab(b.dataset.tab as Tab)));
  moveIndicator(true);
  enter(app.querySelector("main"), 8);
  renderers[current](document.getElementById("panel")!);
  offerBuiltin();
}

// The selection highlight rides one spring; the first placement snaps.
const indicator = new Spring(0, 0.32, 1);
function moveIndicator(snap = false) {
  const tab = app.querySelector<HTMLElement>(".tab.active")!;
  const el = app.querySelector<HTMLElement>(".indicator")!;
  const place = (y: number) => (el.style.transform = `translateY(${y}px)`);
  if (snap) {
    indicator.snap(tab.offsetTop);
    place(indicator.x);
  } else drive(indicator.to(tab.offsetTop), place);
}

// Opacity, lift and blur of a page or its ghost; reduced motion keeps only the opacity.
function paintPage(el: HTMLElement) {
  const { o, y } = springsOf(el);
  const op = Math.min(1, Math.max(0, o.x));
  el.style.opacity = op >= 0.999 ? "" : String(op);
  el.style.transform = reduceMotion.matches || Math.abs(y.x) < 0.01 ? "" : `translateY(${y.x}px)`;
  el.style.filter = reduceMotion.matches || op >= 0.999 ? "" : `blur(${(1 - op) * 4}px)`;
}

// Copy the page as it is into a ghost that fades away in the direction it leaves, from its current motion.
function ghostOf(page: HTMLElement, dir: number) {
  const g = page.cloneNode(true) as HTMLElement;
  g.removeAttribute("id");
  g.querySelectorAll("[id]").forEach((n) => n.removeAttribute("id"));
  g.classList.add("ghost");
  g.setAttribute("aria-hidden", "true");
  g.setAttribute("inert", "");
  const main = page.parentElement!;
  Object.assign(g.style, { top: `${page.offsetTop - main.scrollTop}px`, left: `${page.offsetLeft}px`, width: `${page.offsetWidth}px` });
  main.append(g);
  const from = springsOf(page);
  const to = springsOf(g);
  for (const k of ["o", "y"] as const) Object.assign(to[k], { x: from[k].x, v: from[k].v });
  to.o.to(0, 0.28);
  to.y.to(-dir * 10, 0.38);
  paintPage(g);
  drive(to.y, () => paintPage(g));
  drive(to.o, () => paintPage(g), () => g.remove());
}

async function switchTab(t: Tab) {
  if (t === current) return;
  const dir = Math.sign(tabs.indexOf(t) - tabs.indexOf(current));
  current = t;
  app.querySelectorAll<HTMLButtonElement>(".tab").forEach((b) => {
    const on = b.dataset.tab === t;
    b.classList.toggle("active", on);
    on ? b.setAttribute("aria-current", "page") : b.removeAttribute("aria-current");
  });
  moveIndicator();
  const main = app.querySelector("main")!;
  const page = main.querySelector<HTMLElement>(".page")!;
  ghostOf(page, dir);
  // Hide the old content under the ghost while the new page renders.
  const p = springsOf(page);
  p.o.snap(0);
  p.y.snap(reduceMotion.matches ? 0 : dir * 14);
  paintPage(page);
  main.scrollTop = 0;
  main.querySelector("h1")!.textContent = t;
  try {
    await renderers[t](document.getElementById("panel")!);
  } finally {
    if (current === t) {
      p.o.to(1, 0.28);
      p.y.to(0, 0.38);
      drive(p.y, () => paintPage(page));
      drive(p.o, () => paintPage(page));
    }
  }
}

wireControls(document);

// Refresh lists when the window comes back from the tray.
window.addEventListener("focus", () => {
  const panel = document.getElementById("panel");
  if (panel && current !== "Settings") flip(panel, () => renderers[current](panel));
});

invoke<"first_run" | "speech_model" | "cleanup_model" | "renamed" | null>("needs_setup")
  .then((setup) => (setup ? startOnboarding(app, renderApp, setup === "first_run" ? undefined : setup) : renderApp()))
  // Say why instead of leaving an empty window.
  .catch((e) => (app.innerHTML = `<p class="startup-error">Voozi could not start: ${esc(String(e))}</p>`));
