// The auto-scroll rule of the message list: new text stays in view while
// the user is at the bottom; as soon as they scroll up to read, by however
// little, the list stays still until they come back down.
//
// The direction of the user's move decides, not where the list stands: a
// touchpad, a key or the first frames of a wheel's animation move a few
// pixels at a time, and a reply written faster than that pulled the list
// back down before the user could get away from the bottom.

/**
 * How far from the bottom, in CSS pixels, a user scrolling back down has
 * come back: a little slack, so that a trackpad's last pixels count.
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

/** Whether `box` shows the very end of its content, to the pixel. */
function isAtBottom(box: ScrollBox): boolean {
  return box.scrollHeight - box.scrollTop - box.clientHeight <= 1
}

/**
 * Keeps a scrollable element at its bottom as content is added, unless the
 * user has scrolled up. Used as a Svelte attachment: `{@attach follower.attach}`.
 */
export class BottomFollower {
  #following = true
  /** Where the element was scrolled when last looked at. */
  #lastTop = 0

  /** Starts following `element`; returns the function that stops it. */
  attach = (element: HTMLElement): (() => void) => {
    this.#lastTop = element.scrollTop
    const onScroll = () => this.#lookAt(element)
    // The wheel says where the user is going before the list moves.
    const onWheel = (event: WheelEvent) => {
      if (event.deltaY < 0) {
        this.#following = false
      }
    }
    // Any change inside the list (a new message, a streamed chunk, a
    // re-rendered reply) may make it taller.
    const observer = new MutationObserver(() => {
      // The user may have moved since the last scroll event.
      this.#lookAt(element)
      if (this.#following) {
        element.scrollTop = element.scrollHeight
        this.#lastTop = element.scrollTop
      }
    })
    element.addEventListener('scroll', onScroll, { passive: true })
    element.addEventListener('wheel', onWheel, { passive: true })
    observer.observe(element, { childList: true, subtree: true, characterData: true })
    return () => {
      observer.disconnect()
      element.removeEventListener('scroll', onScroll)
      element.removeEventListener('wheel', onWheel)
    }
  }

  /** Follows again from the next change, wherever the user had scrolled. */
  resume(): void {
    this.#following = true
  }

  /**
   * Notes where the user took `element` since it was last looked at: up
   * stops the following, back down near the bottom starts it again. A list
   * that got shorter is scrolled up by the browser, not by the user: it
   * still shows its end.
   */
  #lookAt(element: HTMLElement): void {
    const top = element.scrollTop
    if (top < this.#lastTop && !isAtBottom(element)) {
      this.#following = false
    } else if (top > this.#lastTop && isNearBottom(element)) {
      this.#following = true
    }
    this.#lastTop = top
  }
}
