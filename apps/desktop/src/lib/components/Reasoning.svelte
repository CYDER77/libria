<!--
  What the model thought before it answered: folded, above the answer. While
  the model thinks, it says for how long, and opens on what comes.
-->
<script lang="ts">
  import { i18n } from '../i18n'
  import Markdown from './Markdown.svelte'

  interface Props {
    /** What the model thought, in Markdown. */
    source: string
    /** When it started, in ms since the Unix epoch, while it thinks; null once it is over. */
    since: number | null
    /** Whether the model can be asked to stop thinking and answer. */
    canEnd: boolean
    /** Whether it was asked to: closing its reasoning takes it a few seconds. */
    ending: boolean
    /** Asks it to. */
    onEnd: () => void
    /** Opens a web link in the user's browser. */
    onOpenLink: (url: string) => Promise<void>
    /** Puts text on the clipboard. */
    onCopy: (text: string) => Promise<void>
  }

  let { source, since, canEnd, ending, onEnd, onOpenLink, onCopy }: Props = $props()

  let open = $state(false)
  let now = $state(Date.now())
  const seconds = $derived(since === null ? 0 : Math.max(0, Math.floor((now - since) / 1_000)))

  $effect(() => {
    if (since === null) {
      return
    }
    now = Date.now()
    const timer = setInterval(() => (now = Date.now()), 1_000)
    return () => clearInterval(timer)
  })
</script>

<div class="reasoning">
  <details bind:open>
    <summary>
      <span>{since === null ? i18n.m.chat.reasoning : i18n.m.chat.thinkingFor(seconds)}</span>
    </summary>
    <!-- Not rendered while folded: it may be long, and grows with each word. -->
    {#if open}
      <div class="text">
        <Markdown {source} {onOpenLink} {onCopy} />
      </div>
    {/if}
  </details>
  {#if since !== null && canEnd}
    <button type="button" class="skip" disabled={ending} onclick={onEnd}>
      {ending ? i18n.m.chat.answerComing : i18n.m.chat.skipToAnswer}
    </button>
  {/if}
</div>

<style>
  .reasoning {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.35rem 1rem;
    margin-bottom: 0.6rem;
    color: var(--text-muted);
    font-size: 0.92rem;
  }

  details {
    flex: 1;
    min-width: 0;
  }

  /* Open, it takes the whole width, and the button goes below. */
  details[open] {
    flex-basis: 100%;
  }

  summary {
    width: fit-content;
    padding: 0.1rem 0.3rem 0.1rem 0;
    border-radius: 6px;
    cursor: pointer;
    font-variant-numeric: tabular-nums;
  }

  summary:hover {
    color: var(--text);
  }

  .text {
    margin-top: 0.4rem;
    padding-left: 0.9rem;
    border-left: 2px solid var(--border-strong);
  }

  .skip {
    padding: 0.15rem 0.7rem;
    background: transparent;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    color: var(--text);
    font-size: 0.85rem;
    cursor: pointer;
  }

  .skip:hover:not(:disabled) {
    background: var(--surface-sunken);
  }

  .skip:disabled {
    border-style: dashed;
    color: var(--text-muted);
    cursor: default;
  }
</style>
