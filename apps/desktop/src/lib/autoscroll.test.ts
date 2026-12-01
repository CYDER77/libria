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
      scrollTop: {
        get: () => scrollTop,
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

  beforeEach(() => {
    height = 1000
    list = makeList()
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
