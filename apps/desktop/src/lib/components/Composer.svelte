<!--
  Where the user writes. Enter sends, Shift+Enter starts a new line; while
  the model writes, a Stop button (or Escape) replaces Send. Below, for a
  model that obeys, how it thinks before it answers.
-->
<script lang="ts">
  import type { ThinkingChoice, ThinkingControls } from '../api'
  import { i18n } from '../i18n'
  import ThinkingOptions from './ThinkingOptions.svelte'

  interface Props {
    /** Whether a model is ready to read what is written. */
    enabled: boolean
    /** Whether the model is writing a reply. */
    generating: boolean
    /** How the model thinks before its next replies. */
    thinking: ThinkingChoice
    /** What the model obeys of it; null without a model. */
    controls: ThinkingControls | null
    /** Called with the text to send. */
    onSend: (text: string) => void
    /** Called to stop the reply being written. */
    onStop: () => void
    /** Called with the user's choice of how the model thinks. */
    onThinking: (thinking: ThinkingChoice) => void
  }

  let { enabled, generating, thinking, controls, onSend, onStop, onThinking }: Props = $props()

  let text = $state('')
  let field = $state<HTMLTextAreaElement>()

  const canSend = $derived(enabled && !generating && text.trim() !== '')

  /** The tallest the field grows, in pixels, before it scrolls. */
  const MAX_FIELD_HEIGHT = 220

  function send(): void {
    if (!canSend) {
      return
    }
    onSend(text)
    text = ''
    field?.focus()
  }

  function onsubmit(event: SubmitEvent): void {
    event.preventDefault()
    send()
  }

  function onkeydown(event: KeyboardEvent): void {
    // While an input method composes a character (Chinese, Japanese…),
    // Enter confirms the character: it must not send.
    if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
      event.preventDefault()
      send()
    } else if (event.key === 'Escape' && generating) {
      event.preventDefault()
      onStop()
    }
  }

  /** Puts the focus in the field, for example after a new conversation is started. */
  export function focus(): void {
    field?.focus()
  }

  // The field grows with its text, up to a limit.
  $effect(() => {
    void text
    if (field !== undefined) {
      field.style.height = 'auto'
      field.style.height = `${Math.min(field.scrollHeight, MAX_FIELD_HEIGHT)}px`
    }
  })

  // When the focused button disappears (Stop at the end of a reply, the
  // model picker once a model is loaded), the focus would fall back to the
  // page itself: hand it to the field instead.
  $effect(() => {
    const focusIsLost =
      document.activeElement === null || document.activeElement === document.body
    if (enabled && !generating && focusIsLost) {
      field?.focus()
    }
  })
</script>

<form class="composer" {onsubmit}>
  <div class="box" class:disabled={!enabled}>
    <textarea
      bind:this={field}
      bind:value={text}
      rows="1"
      disabled={!enabled}
      aria-label={i18n.m.chat.message}
      aria-describedby="composer-hint"
      placeholder={enabled ? i18n.m.chat.placeholder : i18n.m.chat.placeholderNoModel}
      {onkeydown}
    ></textarea>
    {#if generating}
      <button type="button" class="action stop" onclick={onStop}>
        <span class="stop-mark" aria-hidden="true"></span>
        {i18n.m.chat.stop}
      </button>
    {:else}
      <button type="submit" class="action send" disabled={!canSend}>{i18n.m.chat.send}</button>
    {/if}
  </div>
  <div class="below">
    <p id="composer-hint" class="hint">
      {generating ? i18n.m.chat.hintGenerating : i18n.m.chat.hint}
    </p>
    {#if controls !== null}
      <ThinkingOptions choice={thinking} {controls} onChange={onThinking} />
    {/if}
  </div>
</form>

<style>
  .composer {
    padding: 0.75rem 1.5rem 1rem;
  }

  .box {
    display: flex;
    align-items: flex-end;
    gap: 0.5rem;
    max-width: var(--column);
    margin: 0 auto;
    padding: 0.45rem 0.45rem 0.45rem 1.1rem;
    background: var(--surface);
    border: 1px solid var(--border-strong);
    border-radius: 14px;
    box-shadow: var(--shadow);
    transition:
      border-color 120ms ease,
      box-shadow 120ms ease;
  }

  /* The box draws the field's focus ring, around both field and button. */
  .box:focus-within {
    border-color: var(--accent);
    box-shadow:
      0 0 0 3px var(--accent-soft),
      var(--shadow);
  }

  .box.disabled {
    background: var(--surface-sunken);
    box-shadow: none;
  }

  textarea {
    flex: 1;
    min-height: 2.4rem;
    max-height: 220px;
    padding: 0.45rem 0;
    border: none;
    background: none;
    line-height: 1.5;
    resize: none;
  }

  textarea:focus-visible {
    outline: none;
  }

  textarea::placeholder {
    color: var(--text-muted);
    opacity: 1;
  }

  textarea:disabled {
    cursor: not-allowed;
  }

  .action {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    min-height: 2.4rem;
    padding: 0 1.05rem;
    border: 1px solid transparent;
    border-radius: 10px;
    font-weight: 560;
    cursor: pointer;
    transition:
      background-color 120ms ease,
      color 120ms ease;
  }

  .send {
    background: var(--accent);
    color: var(--accent-contrast);
  }

  .send:hover:not(:disabled) {
    background: var(--accent-hover);
  }

  .send:disabled {
    background: var(--surface-sunken);
    color: var(--text-muted);
    cursor: default;
  }

  .stop {
    background: transparent;
    border-color: var(--border-strong);
  }

  .stop:hover {
    background: var(--surface-sunken);
  }

  .stop-mark {
    width: 0.6rem;
    height: 0.6rem;
    border-radius: 2px;
    background: currentColor;
  }

  .below {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    max-width: var(--column);
    margin: 0.45rem auto 0;
    padding: 0 0.45rem 0 1.1rem;
    color: var(--text-muted);
    font-size: 0.78rem;
  }

  .hint {
    flex: 1 1 0;
    min-width: 9rem;
    margin: 0;
  }
</style>
