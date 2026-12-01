import process from 'node:process'

import { svelte } from '@sveltejs/vite-plugin-svelte'
import { svelteTesting } from '@testing-library/svelte/vite'
import { defineConfig } from 'vitest/config'

// Set by the Tauri CLI when the app runs on a device other than this
// machine (mobile development); unset for desktop development.
const host = process.env.TAURI_DEV_HOST

// https://vite.dev/config/ — the server options follow the Tauri template.
// `defineConfig` comes from Vitest so that the same file also holds the
// test settings.
export default defineConfig({
  // svelteTesting only acts under Vitest: it makes tests load Svelte's
  // browser build and unmounts components after each test.
  plugins: [svelte(), svelteTesting()],
  // Keep the Rust compiler's errors visible in the terminal.
  clearScreen: false,
  server: {
    // tauri.conf.json points the window at this port, so it must not move.
    port: 1420,
    strictPort: true,
    host: host || '127.0.0.1',
    hmr: host ? { protocol: 'ws', host, port: 1421 } : undefined,
    watch: {
      // Rust sources are rebuilt by the Tauri CLI, not by Vite.
      ignored: ['**/src-tauri/**'],
    },
  },
  test: {
    // A simulated DOM, without a real browser. DOMPurify supports jsdom;
    // its authors warn against the faster happy-dom.
    environment: 'jsdom',
    include: ['src/**/*.test.ts'],
    setupFiles: ['src/lib/testing/setup.ts'],
  },
})
