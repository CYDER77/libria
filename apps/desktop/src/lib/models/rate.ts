// How fast a download goes, measured from its progress reports, and how
// long it has left at that pace.

/** One progress report: the bytes on disk at a moment, in milliseconds. */
interface Sample {
  bytes: number
  at: number
}

/**
 * Measures a download's speed over its last few seconds of reports: long
 * enough to smooth the bursts of a network, short enough to follow a
 * change of pace.
 */
export class RateMeter {
  #window: number
  #samples: Sample[] = []

  /** A meter keeping the reports of the last `window` milliseconds. */
  constructor(window = 5_000) {
    this.#window = window
  }

  /**
   * Records `bytes` on disk at `at` milliseconds. A count that goes back
   * (the download restarted) starts the measure again.
   */
  add(bytes: number, at: number): void {
    const last = this.#samples.at(-1)
    if (last !== undefined && bytes < last.bytes) {
      this.#samples = []
    }
    this.#samples.push({ bytes, at })
    this.#samples = this.#samples.filter((sample) => sample.at >= at - this.#window)
  }

  /** The bytes per second over the reports kept, or null until there are two apart. */
  get bytesPerSecond(): number | null {
    const first = this.#samples.at(0)
    const last = this.#samples.at(-1)
    if (first === undefined || last === undefined || last.at <= first.at) {
      return null
    }
    return ((last.bytes - first.bytes) * 1_000) / (last.at - first.at)
  }
}

/**
 * The seconds a download has left at `bytesPerSecond`, rounded up; null
 * when its speed is not known, or nil.
 */
export function remainingSeconds(
  sizeBytes: number,
  downloadedBytes: number,
  bytesPerSecond: number | null,
): number | null {
  if (bytesPerSecond === null || bytesPerSecond <= 0) {
    return null
  }
  return Math.ceil((sizeBytes - downloadedBytes) / bytesPerSecond)
}
