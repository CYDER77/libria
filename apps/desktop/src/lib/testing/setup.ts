// Runs before every test file (vite.config.ts, `setupFiles`): what jsdom
// lacks, and a clean slate before each test.

import { beforeEach } from 'vitest'

import { installFakeMatchMedia, setNarrowWindow } from './media'

installFakeMatchMedia()

beforeEach(() => {
  // What a test stores (the last conversation, the folded sidebar) must
  // not leak into the next one.
  localStorage.clear()
  setNarrowWindow(false)
})
