import process from 'node:process'

import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'

// Set by the Tauri CLI when the app runs on a device other than this
// machine (mobile development); unset for desktop development.
const host = process.env.TAURI_DEV_HOST

// https://vite.dev/config/ — the server options follow the Tauri template.
export default defineConfig({
  plugins: [svelte()],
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
})
