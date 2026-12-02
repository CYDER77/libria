// Small choices the page remembers between two runs (the conversation
// last open, the folded sidebar), kept in the webview's local storage.
// Storage can be missing or refused (private mode, cleared site data): the
// choice is then simply not remembered, and nothing fails.

/** What was stored under `key`, or null when nothing was or storage is refused. */
export function readStored(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

/** Stores `value` under `key`, or forgets the key when `value` is null. */
export function store(key: string, value: string | null): void {
  try {
    if (value === null) {
      localStorage.removeItem(key)
    } else {
      localStorage.setItem(key, value)
    }
  } catch {
    // Not remembered; the page goes on.
  }
}
