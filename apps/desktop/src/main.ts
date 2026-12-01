import { mount } from 'svelte'

import './styles/theme.css'
import App from './App.svelte'
import { tauriBackend } from './lib/api'
import { i18n } from './lib/i18n'

// Lets the webview pick the right fonts, hyphenation and screen-reader voice.
document.documentElement.lang = i18n.locale

const target = document.getElementById('app')
if (target === null) {
  throw new Error('index.html has no #app element to mount the UI into')
}

export default mount(App, { target, props: { backend: tauriBackend } })
