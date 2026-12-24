export type Profile = "textbook" | "natural" | "casual";
type Rules = Record<string, Profile>;

export const PROFILES: [Profile, string][] = [
  ["textbook", "Textbook (careful, grammar fixed)"],
  ["natural", "Natural (keeps your punctuation)"],
  ["casual", "Casual (like a text message)"],
];

/** macOS puts invisible direction marks in some app names (WhatsApp's starts with U+200E). */
const plain = (name: string) => name.replace(/[\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, "").trim();
const key = (name: string) => plain(name).toLowerCase();

export function sortedRules(rules: Rules): [string, Profile][] {
  return Object.entries(rules).sort(([a], [b]) => a.localeCompare(b, undefined, { sensitivity: "base" }));
}

/** A copy with the rule added, replacing any spelled the same but for case. A blank name adds nothing. */
export function addRule(rules: Rules, name: string, profile: Profile): Rules {
  const app = plain(name);
  if (!app) return { ...rules };
  const others = Object.entries(rules).filter(([k]) => key(k) !== key(app));
  return Object.fromEntries([...others, [app, profile]]);
}

export function removeRule(rules: Rules, name: string): Rules {
  const out = { ...rules };
  delete out[name];
  return out;
}

/** Apps from history, in order, that could still get a rule. */
export function recentApps(items: { app: string | null }[], rules: Rules, max = 8): string[] {
  const seen = new Set(Object.keys(rules).map(key));
  const out: string[] = [];
  for (const { app } of items) {
    const name = app && plain(app);
    if (!name || seen.has(key(name))) continue;
    seen.add(key(name));
    out.push(name);
  }
  return out.slice(0, max);
}

/** Runs jobs one after another, so a save never starts from settings another save is about to change. */
export function serially() {
  let last: Promise<unknown> = Promise.resolve();
  return <T>(job: () => Promise<T>): Promise<T> => {
    const next = last.then(job);
    last = next.catch(() => {});
    return next;
  };
}
