import { describe, expect, it } from 'vitest'

import { RateMeter, remainingSeconds } from './rate'

describe('RateMeter', () => {
  it('knows no speed until two samples, a moment apart', () => {
    const meter = new RateMeter()

    expect(meter.bytesPerSecond).toBeNull()
    meter.add(1_000, 0)
    expect(meter.bytesPerSecond).toBeNull()
    meter.add(1_000, 0)
    expect(meter.bytesPerSecond).toBeNull()
  })

  it('gives the bytes per second over the samples it keeps', () => {
    const meter = new RateMeter()

    meter.add(0, 0)
    meter.add(1_000_000, 500)
    meter.add(3_000_000, 1_000)

    expect(meter.bytesPerSecond).toBe(3_000_000)
  })

  it('forgets the samples older than its window, to follow a change of pace', () => {
    const meter = new RateMeter(2_000)

    meter.add(0, 0)
    meter.add(10_000_000, 1_000)
    meter.add(11_000_000, 2_000)
    meter.add(12_000_000, 3_000)

    expect(meter.bytesPerSecond).toBe(1_000_000)
  })

  it('starts again when the count goes back', () => {
    const meter = new RateMeter()
    meter.add(0, 0)
    meter.add(5_000_000, 1_000)

    meter.add(0, 2_000)

    expect(meter.bytesPerSecond).toBeNull()
  })
})

describe('remainingSeconds', () => {
  it('divides what is left by the speed, rounded up', () => {
    expect(remainingSeconds(10_000_000, 4_000_000, 2_500_000)).toBe(3)
  })

  it('is unknown without a speed', () => {
    expect(remainingSeconds(10_000_000, 4_000_000, null)).toBeNull()
    expect(remainingSeconds(10_000_000, 4_000_000, 0)).toBeNull()
  })
})
