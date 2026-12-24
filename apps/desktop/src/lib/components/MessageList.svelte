<!--
  The conversation, scrolled by itself. New text stays in view unless the
  user has scrolled up to read; sending a message brings the view back down.
-->
<script lang="ts">
  import { BottomFollower } from '../autoscroll'
  import type { ChatMessage } from '../chat/session.svelte'
  import { i18n } from '../i18n'
  import MessageItem from './MessageItem.svelte'

  interface Props {
    /**
     * Names the conversation shown: when it changes, the list follows the
     * bottom of the new one, wherever the user had scrolled the old one.
     */
    conversation?: string | null
    /** The conversation, oldest message first. */
    messages: readonly ChatMessage[]
    /** Whether the reply being asked for waits for the model to be free. */
    waiting?: boolean
    /** Whether the model thinks now and can be asked for its answer. */
    canEndReasoning?: boolean
    /** Whether the model can go on now with the last reply, cut by its length. */
    canContinue?: boolean
    /** Whether the last message got no answer, and none is on its way. */
    unanswered?: boolean
    /** Whether the model can be asked again now for that answer. */
    canRetry?: boolean
    /** Asks the model, still thinking, for its answer. */
    onEndReasoning: () => void
    /** Has the model go on with the last reply. */
    onContinue: () => void
    /** Asks the model again for the answer the last message did not get. */
    onRetry: () => void
    /** Starts a new conversation. */
    onNewConversation: () => void
    /** Opens a web link in the user's browser. */
    onOpenLink: (url: string) => Promise<void>
    /** Puts text on the clipboard. */
    onCopy: (text: string) => Promise<void>
  }

  let {
    conversation = null,
    messages,
    waiting = false,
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

  const follower = new BottomFollower()
  const userTurns = $derived(messages.filter((message) => message.role === 'user').length)
  const writing = $derived(messages.some((message) => message.streaming))
  // Derived, so that the effect below runs when the value changes, not
  // each time the prop is read again.
  const shownConversation = $derived(conversation)

  // `.pre` runs before the DOM changes, so following is back on before the
  // new message lands in the list.
  $effect.pre(() => {
    void userTurns
    void shownConversation
    follower.resume()
  })
</script>

<!-- Focusable so that the keyboard can scroll it (arrows, Page Up/Down). -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class="scroller"
  role="log"
  aria-label={i18n.m.chat.conversation}
  aria-busy={writing}
  tabindex="0"
  {@attach follower.attach}
>
  <ol class="turns">
    <!-- Keyed by conversation too: a reasoning opened in one is not open in the next. -->
    {#each messages as message, index (`${conversation}/${index}`)}
      <MessageItem
        {message}
        waiting={waiting && message.streaming}
        last={index === messages.length - 1}
        {canEndReasoning}
        {canContinue}
        unanswered={unanswered && index === messages.length - 1}
        {canRetry}
        {onEndReasoning}
        {onContinue}
        {onRetry}
        {onNewConversation}
        {onOpenLink}
        {onCopy}
      />
    {/each}
  </ol>
</div>

<style>
  .scroller {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 1.5rem 1.5rem 0.5rem;
    scrollbar-gutter: stable;
  }

  .scroller:focus-visible {
    outline-offset: -4px;
    border-radius: var(--radius);
  }

  /* The names hang in the left margin, so the text column lines up with
     the field below. */
  .turns {
    max-width: calc(var(--column) + 2 * (var(--gutter) + 1.5rem));
    margin: 0 auto;
    padding: 0 calc(var(--gutter) + 1.5rem) 0 0;
    list-style: none;
  }

  /* By the width of the conversation, not the window's: the sidebar takes
     part of it (the `chat` container is declared in App.svelte). */
  @container chat (max-width: 64rem) {
    .turns {
      padding-right: 0;
    }
  }
</style>
