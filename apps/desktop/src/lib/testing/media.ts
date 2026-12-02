// jsdom has no `window.matchMedia`, which the sidebar uses to know whether
// the window is narrow. This fake plays the window's width: it is wide
// unless a test calls `setNarrowWindow(true)`. Installed for every test by
// setup.ts.

import { NARROW_WINDOW } from '../layout.svelte'

let narrow = false
const queries = new Set<FakeMediaQueryList>()

/** A media query whose answer follows `setNarrowWindow`. */
class FakeMediaQueryList extends EventTarget implements MediaQueryList {
  readonly media: string
  onchange: ((this: MediaQueryList, event: MediaQueryListEvent) => unknown) | null = null

  constructor(media: string) {
    super()
    this.media = media
  }

  /** Only the narrow-window query is known; any other never matches. */
  get matches(): boolean {
    return narrow && this.media === NARROW_WINDOW
  }

  // The old listener API, kept by the interface; unused by Svelte.
  addListener(): void {}
  removeListener(): void {}
}

/** Puts the fake in place of `window.matchMedia`. */
export function installFakeMatchMedia(): void {
  window.matchMedia = (media: string) => {
    const query = new FakeMediaQueryList(media)
    queries.add(query)
    return query
  }
}

/** Plays a window resized to narrow (`true`) or wide (`false`). */
export function setNarrowWindow(value: boolean): void {
  narrow = value
  for (const query of queries) {
    query.dispatchEvent(new Event('change'))
  }
}
