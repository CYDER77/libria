// The auto-scroll rule of the message list: new text stays in view while
// the user is at the bottom; once they scroll up to read, the list stays
// still until they come back down.

/**
 * How far from the bottom, in CSS pixels, still counts as "at the bottom":
 * a little slack, so that a trackpad's last pixels or a line of text added
 * between two scroll events does not stop the following.
 */
export const FOLLOW_THRESHOLD_PX = 48

/** The scroll position of a box, as the DOM reports it. */
export interface ScrollBox {
  scrollTop: number
  clientHeight: number
  scrollHeight: number
}

/** Whether `box` is scrolled to its bottom, give or take the threshold. */
export function isNearBottom(box: ScrollBox): boolean {
  return box.scrollHeight - box.scrollTop - box.clientHeight <= FOLLOW_THRESHOLD_PX
}

/**
 * Keeps a scrollable element at its bottom as content is added, unless the
 * user has scrolled up. Used as a Svelte attachment: `{@attach follower.attach}`.
 */
export class BottomFollower {
  #following = true

  /** Starts following `element`; returns the function that stops it. */
  attach = (element: HTMLElement): (() => void) => {
    const onScroll = () => {
      this.#following = isNearBottom(element)
    }
    // Any change inside the list (a new message, a streamed chunk, a
    // re-rendered reply) may make it taller.
    const observer = new MutationObserver(() => {
      if (this.#following) {
        element.scrollTop = element.scrollHeight
      }
    })
    element.addEventListener('scroll', onScroll, { passive: true })
    observer.observe(element, { childList: true, subtree: true, characterData: true })
    return () => {
      observer.disconnect()
      element.removeEventListener('scroll', onScroll)
    }
  }

  /** Follows again from the next change, wherever the user had scrolled. */
  resume(): void {
    this.#following = true
  }
}
