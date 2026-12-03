import { beforeEach, describe, expect, it } from 'vitest'

import { BottomFollower, FOLLOW_THRESHOLD_PX, isNearBottom } from './autoscroll'

describe('isNearBottom', () => {
  const box = { clientHeight: 400, scrollHeight: 1000 }

  it('is true at the very bottom', () => {
    expect(isNearBottom({ ...box, scrollTop: 600 })).toBe(true)
  })

  it('is true a few pixels above the bottom', () => {
    expect(isNearBottom({ ...box, scrollTop: 600 - FOLLOW_THRESHOLD_PX })).toBe(true)
  })

  it('is false once the user has scrolled further up', () => {
    expect(isNearBottom({ ...box, scrollTop: 600 - FOLLOW_THRESHOLD_PX - 1 })).toBe(false)
  })

  it('is true when everything fits without scrolling', () => {
    expect(isNearBottom({ clientHeight: 400, scrollHeight: 300, scrollTop: 0 })).toBe(true)
  })
})

describe('BottomFollower', () => {
  /** Lets the MutationObserver callback run. */
  const flush = () => new Promise((resolve) => setTimeout(resolve, 0))

  let list: HTMLElement
  let follower: BottomFollower
  let detach: () => void
  let height: number

  // jsdom computes no layout: the sizes are played by hand.
  function makeList(): HTMLElement {
    const element = document.createElement('div')
    let scrollTop = 0
    Object.defineProperties(element, {
      clientHeight: { get: () => 400 },
      scrollHeight: { get: () => height },
      // Like a browser, the list never shows more than its content: a
      // list that gets shorter is scrolled back up with it.
      scrollTop: {
        get: () => Math.min(scrollTop, height - 400),
        set: (value: number) => {
          scrollTop = Math.min(value, height - 400)
        },
      },
    })
    return element
  }

  function userScrollsTo(top: number) {
    list.scrollTop = top
    list.dispatchEvent(new Event('scroll'))
  }

  async function newTextArrives() {
    height += 100
    list.append(document.createTextNode('more'))
    await flush()
  }

  /** The bottom of the list, where it shows its newest text. */
  const bottom = () => height - 400

  beforeEach(() => {
    height = 1000
    list = makeList()
    // At its bottom, as the follower keeps a list shown.
    list.scrollTop = 600
    document.body.append(list)
    follower = new BottomFollower()
    detach = follower.attach(list)
  })

  it('keeps the newest text in view', async () => {
    await newTextArrives()

    expect(list.scrollTop).toBe(height - 400)
  })

  it('stops following once the user has scrolled up', async () => {
    userScrollsTo(100)

    await newTextArrives()

    expect(list.scrollTop).toBe(100)
  })

  it('stops following as soon as the user scrolls up, by however little', async () => {
    // A touchpad or a key moves a few pixels at a time: each one is meant.
    userScrollsTo(590)

    await newTextArrives()

    expect(list.scrollTop).toBe(590)
  })

  it('stops following as soon as the user turns the wheel up, before the list moves', async () => {
    list.dispatchEvent(new WheelEvent('wheel', { deltaY: -100 }))

    await newTextArrives()

    expect(list.scrollTop).toBe(600)
  })

  it('stops following when the move up is seen only as new text arrives', async () => {
    // The list moved, but its scroll event has not come yet.
    list.scrollTop = 590

    await newTextArrives()

    expect(list.scrollTop).toBe(590)
  })

  it('keeps following when the list gets shorter at its bottom', async () => {
    // The browser scrolls it back up by 50 pixels: not the user's doing.
    height -= 50
    list.dispatchEvent(new Event('scroll'))

    await newTextArrives()

    expect(list.scrollTop).toBe(bottom())
  })

  it('stays still while the user scrolls back down, until near the bottom', async () => {
    userScrollsTo(100)
    userScrollsTo(300)

    await newTextArrives()

    expect(list.scrollTop).toBe(300)
  })

  it('follows again once the user is back near the bottom', async () => {
    userScrollsTo(100)
    userScrollsTo(bottom() - 20)

    await newTextArrives()

    expect(list.scrollTop).toBe(bottom())
  })

  it('follows again once the user is back at the bottom', async () => {
    userScrollsTo(100)
    userScrollsTo(height - 400)

    await newTextArrives()

    expect(list.scrollTop).toBe(height - 400)
  })

  it('follows again when asked to, even after the user scrolled up', async () => {
    userScrollsTo(100)

    follower.resume()
    await newTextArrives()

    expect(list.scrollTop).toBe(height - 400)
  })

  it('lets go of the element once detached', async () => {
    detach()
    userScrollsTo(100)
    follower.resume()

    await newTextArrives()

    expect(list.scrollTop).toBe(100)
  })
})
