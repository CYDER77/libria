<!--
  The list of conversations, beside the conversation or over it on a
  narrow window: a button to start a new one, then the conversations under
  the day they last changed, in the worker's order (the most recent first).
-->
<script lang="ts">
  import { untrack } from 'svelte'

  import type { ConversationSummary } from '../api'
  import { groupByDay, type Day } from '../chat/grouping'
  import { i18n } from '../i18n'
  import ConversationItem from './ConversationItem.svelte'

  interface Props {
    /** Every conversation, the most recently updated first. */
    conversations: readonly ConversationSummary[]
    /** The conversation on screen; null for a new one not started yet. */
    openId: string | null
    /** The moment that decides what "today" is. */
    now: Date
    /** Whether the system is Apple's, whose shortcuts use Command. */
    apple: boolean
    /**
     * Whether the sidebar takes the focus as it appears: when it opens over
     * the conversation, the keyboard must land in it.
     */
    grabFocus?: boolean
    /** Starts a new conversation. */
    onNew: () => void
    /** Shows the conversation `id`. */
    onOpen: (id: string) => void
    /** Gives the conversation `id` the title the user typed. */
    onRename: (id: string, title: string) => void
    /** Asks to delete the conversation; the caller confirms first. */
    onDelete: (conversation: ConversationSummary) => void
  }

  let {
    conversations,
    openId,
    now,
    apple,
    grabFocus = false,
    onNew,
    onOpen,
    onRename,
    onDelete,
  }: Props = $props()

  const groups = $derived(groupByDay(conversations, now))
  const headings = $derived<Record<Day, string>>({
    today: i18n.m.conversations.today,
    yesterday: i18n.m.conversations.yesterday,
    earlier: i18n.m.conversations.earlier,
  })
  const shortcut = $derived(
    apple ? i18n.m.conversations.shortcutApple : i18n.m.conversations.shortcut,
  )

  /** Focuses the New conversation button as the sidebar appears, if asked to. */
  function focusOnOpen(button: HTMLButtonElement): void {
    // Read once, as the sidebar appears: later changes of the prop do not
    // move the focus.
    if (untrack(() => grabFocus)) {
      button.focus()
    }
  }
</script>

<nav id="sidebar" class="sidebar" aria-label={i18n.m.conversations.list}>
  <button
    type="button"
    class="new"
    title={i18n.m.conversations.newWithShortcut(shortcut)}
    aria-keyshortcuts={apple ? 'Meta+N' : 'Control+N'}
    onclick={onNew}
    {@attach focusOnOpen}
  >
    <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
      <path d="M8 3v10M3 8h10" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </svg>
    {i18n.m.conversations.new}
  </button>

  <div class="scroller">
    {#if groups.length === 0}
      <p class="none">{i18n.m.conversations.none}</p>
    {:else}
      {#each groups as group (group.day)}
        <h2 id="day-{group.day}" class="day">{headings[group.day]}</h2>
        <ul aria-labelledby="day-{group.day}">
          {#each group.conversations as conversation (conversation.id)}
            <ConversationItem
              {conversation}
              current={conversation.id === openId}
              onOpen={() => onOpen(conversation.id)}
              onRename={(title) => onRename(conversation.id, title)}
              onDelete={() => onDelete(conversation)}
            />
          {/each}
        </ul>
      {/each}
    {/if}
  </div>
</nav>

<style>
  .sidebar {
    display: flex;
    flex-direction: column;
    width: 16rem;
    height: 100%;
    min-height: 0;
    border-right: 1px solid var(--border);
    background: var(--bg);
  }

  .new {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin: 0.75rem 0.75rem 0.5rem;
    padding: 0.5rem 0.75rem;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-small);
    background: var(--surface);
    font-size: 0.875rem;
    font-weight: 560;
    cursor: pointer;
  }

  .new:hover {
    border-color: var(--accent);
    color: var(--accent);
  }

  .scroller {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 0.5rem 1rem;
  }

  .day {
    margin: 1rem 0 0.25rem;
    padding: 0 0.6rem;
    color: var(--text-muted);
    font-size: 0.8rem;
    font-variant-caps: all-small-caps;
    font-weight: 600;
    letter-spacing: 0.08em;
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .none {
    margin: 1rem 0.6rem;
    color: var(--text-muted);
    font-size: 0.875rem;
  }
</style>
