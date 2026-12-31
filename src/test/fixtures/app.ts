// Fixtures of the app itself (version, updater plugin).

/**
 * What the updater plugin answers to `plugin:updater|check` when there is a new Release (`check()` wraps it in
 * an `Update`). Mock it with `mockTauri({ "plugin:updater|check": updateMetadata() })`; the default is `null`
 * (no update).
 */
export function updateMetadata(overrides: Partial<UpdateMetadata> = {}): UpdateMetadata {
  return {
    rid: 1,
    currentVersion: "0.1.0",
    version: "0.2.0",
    date: "2026-12-20 12:00:00.0 +00:00:00",
    body: "<!-- lang:en -->\nFaster cleanup.\n<!-- lang:pt-BR -->\nLimpeza mais rápida.",
    rawJson: {},
    ...overrides,
  };
}

export interface UpdateMetadata {
  rid: number;
  currentVersion: string;
  version: string;
  date?: string;
  body?: string;
  rawJson: Record<string, unknown>;
}
