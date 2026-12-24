<!--
  One message of the conversation: who wrote it, in the left margin, and
  its text. The user's text is shown as written; the model's is Markdown,
  under its reasoning. A reply cut by a limit names it, and the last one
  offers a way to go on; a last message without an answer, to try again.
-->
<script lang="ts">
  import type { ChatMessage } from '../chat/session.svelte'
  import { i18n } from '../i18n'
  import { formatNumber } from '../models/format'
  import Markdown from './Markdown.svelte'
  import Reasoning from './Reasoning.svelte'

  interface Props {
    /** The message to show. */
    message: ChatMessage
    /** Whether this reply, still to be written, waits for the model to be free. */
    waiting?: boolean
    /** Whether it is the last message: the only one that can go on. */
    last?: boolean
    /** Whether the model, while it thinks, can be asked for its answer. */
    canEndReasoning?: boolean
    /** Whether the model can go on now with a reply cut by its length. */
    canContinue?: boolean
    /** Whether this message, the last one, got no answer. */
    unanswered?: boolean
    /** Whether the model can be asked again now for that answer. */
    canRetry?: boolean
    /** Asks the model, still thinking, for its answer. */
    onEndReasoning: () => void
    /** Has the model go on with this reply. */
    onContinue: () => void
    /** Asks the model again for the answer this message did not get. */
    onRetry: () => void
    /** Starts a new conversation. */
    onNewConversation: () => void
    /** Opens a web link in the user's browser. */
    onOpenLink: (url: string) => Promise<void>
    /** Puts text on the clipboard. */
    onCopy: (text: string) => Promise<void>
  }

  let {
    message,
    waiting = false,
    last = false,
    canEndReasoning = false,
    canContinue = false,
    unanswered = false,
    canRetry = false,
    onEndReasoning,
    onContinue,
    onRetry,
    onNewConversation,
    onOpenLink,
    onCopy,
  }: Props = $props()

  const fromUser = $derived(message.role === 'user')
  const thinking = $derived(message.thinkingSince !== null)
  const interruption = $derived(message.interruption)
  /** What the model is doing, while it writes this reply. */
  const activity = $derived.by(() => {
    if (thinking) {
      return message.answerAsked ? i18n.m.chat.answerComing : i18n.m.chat.thinking
    }
    return waiting ? i18n.m.chat.waiting : i18n.m.chat.writing
  })

  /** `tokens` as the language writes numbers. */
  function count(tokens: number): string {
    return formatNumber(tokens, i18n.locale)
  }
</script>

{#snippet retry()}
  <button type="button" disabled={!canRetry} onclick={onRetry}>{i18n.m.chat.retry}</button>
{/snippet}

<li class="turn" class:from-user={fromUser}>
  <div class="who">{fromUser ? i18n.m.chat.you : i18n.m.chat.assistant}</div>
  <div class="body">
    {#if fromUser}
      <p class="plain">{message.text}</p>
    {:else}
      {#if message.reasoning !== null}
        <Reasoning
          source={message.reasoning}
          since={message.thinkingSince}
          canEnd={canEndReasoning}
          ending={message.answerAsked}
          onEnd={onEndReasoning}
          {onOpenLink}
          {onCopy}
        />
      {/if}
      {#if message.text !== ''}
        <Markdown source={message.text} {onOpenLink} {onCopy} />
      {/if}
      {#if message.streaming}
        <!-- While the model thinks, the reasoning above shows it already. -->
        <p class="writing" class:visually-hidden={thinking} role="status">
          <span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>
          <!-- Spelled out until the first words arrive, then only for screen readers. -->
          <span class:visually-hidden={message.text !== ''}>{activity}</span>
        </p>
      {/if}
      {#if interruption !== null}
        <div class="cut">
          {#if interruption.kind === 'stopped'}
            <p>{i18n.m.chat.interrupted}</p>
            {#if unanswered}{@render retry()}{/if}
          {:else if interruption.kind === 'max_tokens'}
            <p>{i18n.m.chat.cutByLength(count(interruption.tokens))}</p>
            {#if last}
              <button type="button" disabled={!canContinue} onclick={onContinue}>
                {i18n.m.chat.continue}
              </button>
            {/if}
          {:else}
            <p>{i18n.m.chat.cutByContext(count(interruption.tokens))}</p>
            {#if last}
              <button type="button" onclick={onNewConversation}>{i18n.m.conversations.new}</button>
            {/if}
          {/if}
        </div>
      {/if}
    {/if}
  </div>
  {#if fromUser && unanswered}
    <div class="cut below">
      <p>{i18n.m.chat.noReply}</p>
      {@render retry()}
    </div>
  {/if}
</li>

<style>
  .turn {
    display: grid;
    grid-template-columns: var(--gutter) minmax(0, 1fr);
    column-gap: 1.5rem;
    padding: 1.1rem 0;
  }

  .who {
    padding-top: 0.1rem;
    color: var(--text-muted);
    font-size: 0.95rem;
    font-variant-caps: all-small-caps;
    letter-spacing: 0.08em;
    text-align: right;
    white-space: nowrap;
  }

  .from-user .who {
    padding-top: 0.75rem;
  }

  .from-user .body {
    justify-self: start;
    max-width: 100%;
    padding: 0.65rem 1rem;
    background: var(--surface-sunken);
    border-radius: var(--radius);
  }

  .plain {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .writing {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin: 0.4rem 0 0;
    color: var(--text-muted);
    font-size: 0.9rem;
  }

  .dots {
    display: inline-flex;
    gap: 0.25rem;
  }

  .dots i {
    width: 0.35rem;
    height: 0.35rem;
    border-radius: 50%;
    background: var(--accent);
    animation: breathe 1.2s ease-in-out infinite;
  }

  .dots i:nth-child(2) {
    animation-delay: 0.15s;
  }

  .dots i:nth-child(3) {
    animation-delay: 0.3s;
  }

  @keyframes breathe {
    0%,
    100% {
      opacity: 0.25;
    }
    50% {
      opacity: 1;
    }
  }

  .cut {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.4rem 1rem;
    margin-top: 0.6rem;
    color: var(--text-muted);
    font-size: 0.85rem;
  }

  /* Under the user's text, not in its box: the last column, or the only one. */
  .below {
    grid-column: -2 / -1;
  }

  .cut p {
    margin: 0;
    font-style: italic;
  }

  .cut button {
    padding: 0.25rem 0.8rem;
    background: transparent;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    color: var(--text);
    cursor: pointer;
  }

  .cut button:hover:not(:disabled) {
    background: var(--surface-sunken);
  }

  .cut button:disabled {
    color: var(--text-muted);
    cursor: default;
  }

  /* In a narrow conversation, the name goes above the text. */
  @container chat (max-width: 40rem) {
    .turn {
      grid-template-columns: minmax(0, 1fr);
      row-gap: 0.3rem;
    }

    .who,
    .from-user .who {
      padding-top: 0;
      text-align: left;
    }
  }
</style>
