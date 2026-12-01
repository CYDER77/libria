<!--
  A reply of the model, rendered from Markdown (see lib/markdown.ts for how
  it is made safe). Web links open in the user's browser; code blocks can
  be copied.
-->
<script lang="ts">
  import { i18n } from '../i18n'
  import { isWebLink, renderMarkdown } from '../markdown'

  interface Props {
    /** The Markdown written by the model. */
    source: string
    /** Opens a web link in the user's browser. */
    onOpenLink: (url: string) => Promise<void>
    /** Puts text on the clipboard. */
    onCopy: (text: string) => Promise<void>
  }

  let { source, onOpenLink, onCopy }: Props = $props()

  const html = $derived(renderMarkdown(source, { copy: i18n.m.code.copy }))

  /** How long the copy button shows its outcome before reading "Copy" again. */
  const FEEDBACK_MS = 1500

  function openLink(link: HTMLAnchorElement): void {
    const href = link.getAttribute('href') ?? ''
    if (isWebLink(href)) {
      onOpenLink(href).catch((failure: unknown) => console.error('cannot open link', failure))
    }
  }

  async function copyCode(button: HTMLButtonElement): Promise<void> {
    const code = button.closest('.code-block')?.querySelector('code')?.textContent ?? ''
    try {
      await onCopy(code.replace(/\n$/, ''))
      button.textContent = i18n.m.code.copied
    } catch {
      button.textContent = i18n.m.code.copyFailed
    }
    setTimeout(() => {
      button.textContent = i18n.m.code.copy
    }, FEEDBACK_MS)
  }

  // The links and buttons come from {@html}, so they are not Svelte
  // elements: their clicks are caught here, where they bubble up. A real
  // <button> or <a> also fires `click` from the keyboard (Enter, Space).
  function handleClicks(element: HTMLElement): () => void {
    const onClick = (event: MouseEvent) => {
      if (!(event.target instanceof Element)) {
        return
      }
      const link = event.target.closest('a')
      if (link !== null) {
        // Following the link would replace the whole app with the page.
        event.preventDefault()
        openLink(link)
        return
      }
      const button = event.target.closest('button[data-copy]')
      if (button instanceof HTMLButtonElement) {
        void copyCode(button)
      }
    }
    // A middle click on a link would otherwise try to open a new window.
    const onAuxClick = (event: MouseEvent) => {
      const link = event.target instanceof Element ? event.target.closest('a') : null
      if (link !== null) {
        event.preventDefault()
        openLink(link)
      }
    }
    element.addEventListener('click', onClick)
    element.addEventListener('auxclick', onAuxClick)
    return () => {
      element.removeEventListener('click', onClick)
      element.removeEventListener('auxclick', onAuxClick)
    }
  }
</script>

<div class="markdown" {@attach handleClicks}>
  <!-- Safe: renderMarkdown sanitizes its output with DOMPurify. -->
  {@html html}
</div>

<style>
  /* The HTML comes from {@html}: Svelte cannot scope these rules, hence :global. */
  .markdown {
    overflow-wrap: anywhere;
  }

  .markdown > :global(:first-child) {
    margin-top: 0;
  }

  .markdown > :global(:last-child) {
    margin-bottom: 0;
  }

  .markdown :global(:is(p, ul, ol, blockquote, table)) {
    margin: 0 0 0.85em;
  }

  .markdown :global(:is(ul, ol)) {
    padding-left: 1.4em;
  }

  .markdown :global(li + li) {
    margin-top: 0.25em;
  }

  .markdown :global(:is(h1, h2, h3, h4, h5, h6)) {
    margin: 1.4em 0 0.5em;
    font-size: 1.05em;
    font-weight: 650;
    line-height: 1.35;
  }

  .markdown :global(h1) {
    font-size: 1.2em;
  }

  .markdown :global(h2) {
    font-size: 1.12em;
  }

  .markdown :global(a) {
    color: var(--accent);
    text-decoration-thickness: 1px;
    text-underline-offset: 0.2em;
  }

  .markdown :global(a:hover) {
    color: var(--accent-hover);
  }

  .markdown :global(code) {
    font-family: var(--font-mono);
    font-size: 0.88em;
    background: var(--code-bg);
    border-radius: 4px;
    padding: 0.1em 0.35em;
  }

  .markdown :global(blockquote) {
    margin-left: 0;
    padding-left: 1em;
    border-left: 2px solid var(--border-strong);
    color: var(--text-muted);
  }

  .markdown :global(hr) {
    border: none;
    border-top: 1px solid var(--border);
    margin: 1.6em 0;
  }

  .markdown :global(table) {
    border-collapse: collapse;
    display: block;
    overflow-x: auto;
  }

  .markdown :global(:is(th, td)) {
    border: 1px solid var(--border);
    padding: 0.35em 0.7em;
    text-align: left;
  }

  .markdown :global(.code-block) {
    margin: 1em 0;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--code-bg);
    overflow: hidden;
  }

  .markdown :global(.code-head) {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    min-height: 2.25rem;
    padding: 0 0.4rem 0 0.9rem;
    border-bottom: 1px solid var(--border);
    color: var(--text-muted);
    font-size: 0.8rem;
  }

  .markdown :global(.code-lang) {
    font-family: var(--font-mono);
    letter-spacing: 0.02em;
  }

  .markdown :global(.code-copy) {
    padding: 0.2rem 0.6rem;
    border: 1px solid transparent;
    border-radius: var(--radius-small);
    background: none;
    color: var(--text-muted);
    font-size: 0.8rem;
    cursor: pointer;
  }

  .markdown :global(.code-copy:hover) {
    border-color: var(--border-strong);
    color: var(--text);
  }

  .markdown :global(pre) {
    margin: 0;
    padding: 0.9rem 1rem;
    overflow-x: auto;
    font-size: 0.875rem;
    line-height: 1.55;
  }

  .markdown :global(pre:focus-visible) {
    outline-offset: -2px;
  }

  .markdown :global(pre code) {
    padding: 0;
    background: none;
    border-radius: 0;
    font-size: inherit;
  }
</style>
