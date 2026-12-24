<!--
  The last failure, translated; the user can close it. What the engine said
  of it, when it did, is folded below, to be copied into a bug report.
-->
<script lang="ts">
  import type { Failure } from '../api'
  import type { ThinkingAdvice } from '../chat/thinking'
  import { i18n } from '../i18n'
  import { errorMessage } from '../models/failure'

  interface Props {
    /** The failure to show. */
    failure: Failure
    /** What to change in how the model thinks, against an empty reply. */
    advice?: ThinkingAdvice | null
    /** Called when the user closes the banner. */
    onDismiss: () => void
    /** Puts text on the clipboard. */
    onCopy: (text: string) => Promise<void>
  }

  let { failure, advice = null, onDismiss, onCopy }: Props = $props()

  /** How long the copy button shows its outcome before reading "Copy" again. */
  const FEEDBACK_MS = 1500

  let copy = $state<'copy' | 'copied' | 'copyFailed'>('copy')

  async function copyDetails(details: string): Promise<void> {
    try {
      await onCopy(details)
      copy = 'copied'
    } catch {
      copy = 'copyFailed'
    }
    setTimeout(() => (copy = 'copy'), FEEDBACK_MS)
  }
</script>

<div class="banner" role="alert">
  <div class="what">
    <p>{errorMessage(failure, { advice })}</p>
    <!-- Another failure's details are folded again. -->
    {#key failure}
      {#if failure.details !== null}
        {@const details = failure.details}
        <details>
          <summary>{i18n.m.common.technicalDetails}</summary>
          <pre>{details}</pre>
          <button type="button" class="copy" onclick={() => copyDetails(details)}>
            {i18n.m.code[copy]}
          </button>
        </details>
      {/if}
    {/key}
  </div>
  <button
    type="button"
    class="dismiss"
    aria-label={i18n.m.common.dismiss}
    onclick={onDismiss}
  >
    <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
      <path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </svg>
  </button>
</div>

<style>
  .banner {
    display: flex;
    align-items: flex-start;
    gap: 0.75rem;
    max-width: var(--column);
    margin: 0 auto;
    padding: 0.6rem 0.6rem 0.6rem 1rem;
    border: 1px solid var(--danger-border);
    border-radius: var(--radius);
    background: var(--danger-bg);
    color: var(--danger);
    font-size: 0.9rem;
  }

  .what {
    flex: 1;
    min-width: 0;
  }

  p {
    margin: 0;
    padding-top: 0.1rem;
    overflow-wrap: anywhere;
  }

  details {
    margin-top: 0.4rem;
    font-size: 0.85rem;
  }

  summary {
    cursor: pointer;
  }

  pre {
    max-height: 12rem;
    margin: 0.4rem 0;
    overflow: auto;
    font-family: var(--font-mono);
    font-size: 0.8rem;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .copy {
    padding: 0.2rem 0.6rem;
    border: 1px solid var(--danger-border);
    border-radius: var(--radius-small);
    background: none;
    color: inherit;
    font-size: 0.8rem;
    cursor: pointer;
  }

  .dismiss {
    display: grid;
    place-items: center;
    width: 1.75rem;
    height: 1.75rem;
    border: none;
    border-radius: var(--radius-small);
    background: none;
    color: inherit;
    cursor: pointer;
  }

  .copy:hover,
  .dismiss:hover {
    background: rgb(127 127 127 / 0.15);
  }
</style>
