<!--
  One message of the conversation: who wrote it, in the left margin, and
  its text. The user's text is shown as written; the model's is Markdown.
-->
<script lang="ts">
  import type { ChatMessage } from '../chat/session.svelte'
  import { i18n } from '../i18n'
  import Markdown from './Markdown.svelte'

  interface Props {
    /** The message to show. */
    message: ChatMessage
    /** Whether this reply, still to be written, waits for the model to be free. */
    waiting?: boolean
    /** Opens a web link in the user's browser. */
    onOpenLink: (url: string) => Promise<void>
    /** Puts text on the clipboard. */
    onCopy: (text: string) => Promise<void>
  }

  let { message, waiting = false, onOpenLink, onCopy }: Props = $props()

  const fromUser = $derived(message.role === 'user')
</script>

<li class="turn" class:from-user={fromUser}>
  <div class="who">{fromUser ? i18n.m.chat.you : i18n.m.chat.assistant}</div>
  <div class="body">
    {#if fromUser}
      <p class="plain">{message.text}</p>
    {:else}
      {#if message.text !== ''}
        <Markdown source={message.text} {onOpenLink} {onCopy} />
      {/if}
      {#if message.streaming}
        <p class="writing" role="status">
          <span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>
          <!-- Spelled out until the first words arrive, then only for screen readers. -->
          <span class:visually-hidden={message.text !== ''}>
            {waiting ? i18n.m.chat.waiting : i18n.m.chat.writing}
          </span>
        </p>
      {/if}
      {#if message.interrupted}
        <p class="interrupted">{i18n.m.chat.interrupted}</p>
      {/if}
    {/if}
  </div>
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

  .interrupted {
    margin: 0.6rem 0 0;
    color: var(--text-muted);
    font-size: 0.85rem;
    font-style: italic;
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
