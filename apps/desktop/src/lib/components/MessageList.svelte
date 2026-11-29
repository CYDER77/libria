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
    /** The conversation, oldest message first. */
    messages: readonly ChatMessage[]
    /** Opens a web link in the user's browser. */
    onOpenLink: (url: string) => Promise<void>
    /** Puts text on the clipboard. */
    onCopy: (text: string) => Promise<void>
  }

  let { messages, onOpenLink, onCopy }: Props = $props()

  const follower = new BottomFollower()
  const userTurns = $derived(messages.filter((message) => message.role === 'user').length)
  const writing = $derived(messages.some((message) => message.streaming))

  // `.pre` runs before the DOM changes, so following is back on before the
  // new message lands in the list.
  $effect.pre(() => {
    void userTurns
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
    {#each messages as message, index (index)}
      <MessageItem {message} {onOpenLink} {onCopy} />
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

  @media (max-width: 64rem) {
    .turns {
      padding-right: 0;
    }
  }
</style>
