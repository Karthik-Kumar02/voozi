export type MicList = { default: string | null; names: string[] };

/** Select options for the Microphone row: System default first, then each mic once. */
export function micOptions(list: MicList, saved: string | null): [string, string][] {
  const out: [string, string][] = [["", list.default ? `System default (${list.default})` : "System default"]];
  for (const n of new Set(list.names)) out.push([n, n]);
  if (saved && !list.names.includes(saved)) out.push([saved, `${saved} (not connected)`]);
  return out;
}

/** The mic list, or an empty one (so Settings shows "System default") when listing fails. */
export async function loadMics(list: () => Promise<MicList>): Promise<MicList> {
  try {
    return await list();
  } catch {
    return { default: null, names: [] };
  }
}
