// Turns the model's replies into HTML. The model's output is untrusted: it
// can contain anything, including text written to attack the page. Two
// barriers stand between it and the DOM:
//   1. markdown-it with `html: false` never turns raw HTML from the reply
//      into tags (it shows it as text) and refuses javascript:, vbscript:,
//      file: and most data: links;
//   2. DOMPurify then cleans the HTML markdown-it produced, in case a bug
//      or a future option lets something through.
// Nothing touches the HTML after DOMPurify: changing sanitized markup can
// undo the sanitizing.

import DOMPurify, { type Config } from 'dompurify'
import MarkdownIt, { type Env, type RendererRule } from 'markdown-it'

/** The texts the generated HTML shows, in the UI's language. */
export interface MarkdownLabels {
  /** The label of the copy button of code blocks. */
  copy: string
}

const markdown = new MarkdownIt({
  html: false,
  // Bare URLs become links: models often write them that way.
  linkify: true,
  // Models end lines where they mean a line break.
  breaks: true,
})

// An image would be fetched from wherever the reply points, telling a
// remote server that this reply was read. `![alt](url)` stays a link.
markdown.disable('image')

const escape = markdown.utils.escapeHtml

/**
 * A code block in a frame with its language and a copy button. The button
 * is found by `data-copy` when clicked (see Markdown.svelte).
 */
function codeBlock(code: string, language: string, copyLabel: string): string {
  return (
    '<div class="code-block">' +
    '<div class="code-head">' +
    `<span class="code-lang">${escape(language)}</span>` +
    `<button type="button" class="code-copy" data-copy>${escape(copyLabel)}</button>` +
    '</div>' +
    // Focusable, so that a block wider than the column scrolls from the keyboard.
    `<pre tabindex="0"><code>${escape(code)}</code></pre>` +
    '</div>'
  )
}

// The render rules receive the labels through markdown-it's `env`, a
// free-form object that markdown-it also writes into.
function copyLabelOf(env: Env | undefined): string {
  const label = env?.copyLabel
  return typeof label === 'string' ? label : ''
}

const renderFence: RendererRule = (tokens, index, _options, env) => {
  const token = tokens[index]
  // The info string is the text after the opening fence: "rust", "js title=x"…
  const language = markdown.utils.unescapeAll(token.info).trim().split(/\s+/)[0] ?? ''
  return codeBlock(token.content, language, copyLabelOf(env))
}

const renderIndentedCode: RendererRule = (tokens, index, _options, env) =>
  codeBlock(tokens[index].content, '', copyLabelOf(env))

markdown.renderer.rules.fence = renderFence
markdown.renderer.rules.code_block = renderIndentedCode

const PURIFY_CONFIG: Config = {
  // HTML only: no SVG or MathML, which nothing here needs.
  USE_PROFILES: { html: true },
  // Images and styles can fetch remote URLs; markdown-it emits neither
  // (style only for table alignment, which is not worth the risk).
  FORBID_TAGS: ['img', 'style'],
  FORBID_ATTR: ['style'],
}

/** Removes from `html` everything that could run code or fetch a resource. */
export function sanitize(html: string): string {
  return DOMPurify.sanitize(html, PURIFY_CONFIG)
}

/** The model's Markdown `source` as HTML that is safe to put in the page. */
export function renderMarkdown(source: string, labels: MarkdownLabels): string {
  return sanitize(markdown.render(source, { copyLabel: labels.copy }))
}

/**
 * Whether `href` is an absolute http or https URL: the only links handed to
 * the system's browser. Relative links have no meaning in a reply.
 */
export function isWebLink(href: string): boolean {
  try {
    const { protocol } = new URL(href)
    return protocol === 'http:' || protocol === 'https:'
  } catch {
    return false
  }
}
