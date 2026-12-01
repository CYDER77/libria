// Whether the list of conversations shows. On a wide window it is a column
// beside the conversation, which the user can fold away; the choice is
// remembered. On a narrow window it covers the conversation, so it opens
// only on demand and closes once a conversation is chosen.

import { MediaQuery } from 'svelte/reactivity'

import { readStored, store } from './storage'

/** The windows too narrow for the list and the conversation side by side. */
export const NARROW_WINDOW = '(max-width: 760px)'

/** Where the folded state of the sidebar, on a wide window, is remembered. */
export const SIDEBAR_COLLAPSED_KEY = 'libria.sidebarCollapsed'

/** Whether the sidebar shows, on a window of either width. */
export class SidebarLayout {
  // `MediaQuery` answers whether the query matches now, and makes the
  // getters that read it update when the window crosses the width.
  #narrow = new MediaQuery(NARROW_WINDOW)
  #collapsed = $state(readStored(SIDEBAR_COLLAPSED_KEY) === 'true')
  #drawerOpen = $state(false)

  /** Whether the window is too narrow for the sidebar beside the conversation. */
  get narrow(): boolean {
    return this.#narrow.current
  }

  /** Whether the sidebar shows. */
  get open(): boolean {
    return this.narrow ? this.#drawerOpen : !this.#collapsed
  }

  /** Shows the sidebar if hidden, hides it if shown. */
  toggle(): void {
    if (this.narrow) {
      this.#drawerOpen = !this.#drawerOpen
    } else {
      this.#collapsed = !this.#collapsed
      store(SIDEBAR_COLLAPSED_KEY, this.#collapsed ? 'true' : null)
    }
  }

  /**
   * Gets the sidebar out of the way once the user is done with it (a
   * conversation chosen, Escape): it closes when it covers the
   * conversation, and stays when it sits beside it.
   */
  dismiss(): void {
    this.#drawerOpen = false
  }
}
