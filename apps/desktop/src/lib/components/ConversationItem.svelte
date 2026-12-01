<!--
  One line of the list of conversations: its title, whether its reply
  waits or is being written, and buttons to rename it in place or delete
  it. Renaming turns the title into a field: Enter or leaving the field
  saves, Escape keeps the old title.
-->
<script lang="ts">
  import { TITLE_MAX_CHARS, type ConversationSummary } from '../api'
  import { i18n } from '../i18n'

  interface Props {
    /** The conversation, as the worker lists it. */
    conversation: ConversationSummary
    /** Whether it is the conversation on screen. */
    current: boolean
    /** Shows the conversation. */
    onOpen: () => void
    /** Called with the title the user typed, blank or not: the caller decides. */
    onRename: (title: string) => void
    /** Asks to delete the conversation; the caller confirms first. */
    onDelete: () => void
  }

  let { conversation, current, onOpen, onRename, onDelete }: Props = $props()

  let editing = $state(false)
  let draft = $state('')
  /** Whether the row's button takes the focus back once the field closes. */
  let refocus = false

  const title = $derived(conversation.title ?? i18n.m.conversations.untitled)

  function startEditing(): void {
    draft = conversation.title ?? ''
    editing = true
  }

  function finish(save: boolean, keepFocus: boolean): void {
    // Enter closes the field, which may then lose the focus: act once.
    if (!editing) {
      return
    }
    editing = false
    refocus = keepFocus
    if (save) {
      onRename(draft)
    }
  }

  function onFieldKeydown(event: KeyboardEvent): void {
    // While an input method composes a character, Enter confirms it.
    if (event.key === 'Enter' && !event.isComposing) {
      event.preventDefault()
      finish(true, true)
    } else if (event.key === 'Escape') {
      // Handled: the window must not also close the sidebar.
      event.preventDefault()
      finish(false, true)
    }
  }

  function onRowKeydown(event: KeyboardEvent): void {
    // F2 renames, as in file managers.
    if (event.key === 'F2') {
      event.preventDefault()
      startEditing()
    }
  }

  /** Focuses the field as it appears, its text selected to be typed over. */
  function selectAll(field: HTMLInputElement): void {
    field.focus()
    field.select()
  }

  /** Gives the row's button the focus back when the field it replaces had it. */
  function takeFocusBack(button: HTMLButtonElement): void {
    if (refocus) {
      refocus = false
      button.focus()
    }
  }
</script>

<li class="item" class:current class:editing>
  {#if editing}
    <input
      class="field"
      aria-label={i18n.m.conversations.titleField}
      maxlength={TITLE_MAX_CHARS}
      bind:value={draft}
      onkeydown={onFieldKeydown}
      onblur={() => finish(true, false)}
      {@attach selectAll}
    />
  {:else}
    <button
      type="button"
      class="open"
      aria-current={current ? 'page' : undefined}
      onclick={onOpen}
      ondblclick={startEditing}
      onkeydown={onRowKeydown}
      {@attach takeFocusBack}
    >
      <span class="title">{title}</span>
      {#if conversation.state !== 'idle'}
        <span class="badge {conversation.state}">
          <span class="mark" aria-hidden="true"></span>
          {conversation.state === 'queued'
            ? i18n.m.conversations.queued
            : i18n.m.conversations.generating}
        </span>
      {/if}
    </button>
    <div class="actions">
      <button
        type="button"
        class="icon"
        aria-label={i18n.m.conversations.rename(title)}
        title={i18n.m.conversations.rename(title)}
        onclick={startEditing}
      >
        <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
          <path
            d="M10.5 2.5l3 3L6 13H3v-3z M9 4l3 3"
            fill="none"
            stroke="currentColor"
            stroke-width="1.4"
            stroke-linejoin="round"
          />
        </svg>
      </button>
      <button
        type="button"
        class="icon danger"
        aria-label={i18n.m.conversations.delete(title)}
        title={i18n.m.conversations.delete(title)}
        onclick={onDelete}
      >
        <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
          <path
            d="M2.5 4.5h11 M6 4.5V3h4v1.5 M4 4.5l.7 9h6.6l.7-9 M6.8 7v4.5 M9.2 7v4.5"
            fill="none"
            stroke="currentColor"
            stroke-width="1.3"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
      </button>
    </div>
  {/if}
</li>

<style>
  .item {
    position: relative;
    display: flex;
    align-items: center;
    border-radius: var(--radius-small);
  }

  .item:hover:not(.editing) {
    background: var(--surface-sunken);
  }

  .item.current {
    background: var(--accent-soft);
  }

  .open {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
    padding: 0.4rem 0.6rem;
    border: none;
    border-radius: var(--radius-small);
    background: none;
    font-size: 0.875rem;
    line-height: 1.4;
    text-align: left;
    cursor: pointer;
  }

  .current .open {
    font-weight: 560;
  }

  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .badge {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 0.3rem;
    color: var(--text-muted);
    font-size: 0.72rem;
    font-weight: 500;
  }

  .badge.generating {
    color: var(--accent);
  }

  .mark {
    width: 0.4rem;
    height: 0.4rem;
    border-radius: 50%;
  }

  .queued .mark {
    border: 1.5px solid currentColor;
  }

  .generating .mark {
    background: currentColor;
    animation: pulse 1.2s ease-in-out infinite;
  }

  @keyframes pulse {
    0%,
    100% {
      opacity: 0.3;
    }
    50% {
      opacity: 1;
    }
  }

  /* The buttons show on the row under the pointer, the row with the focus
     and the row on screen; always where there is no pointer to hover. */
  .actions {
    display: flex;
    flex: none;
    padding-right: 0.2rem;
    opacity: 0;
  }

  .item:hover .actions,
  .item:focus-within .actions,
  .item.current .actions {
    opacity: 1;
  }

  @media (hover: none) {
    .actions {
      opacity: 1;
    }
  }

  .icon {
    display: grid;
    place-items: center;
    width: 1.6rem;
    height: 1.6rem;
    border: none;
    border-radius: var(--radius-small);
    background: none;
    color: var(--text-muted);
    cursor: pointer;
  }

  .icon:hover {
    background: rgb(127 127 127 / 0.15);
    color: var(--text);
  }

  .icon.danger:hover {
    color: var(--danger);
  }

  .field {
    flex: 1;
    min-width: 0;
    padding: 0.35rem 0.55rem;
    border: 1px solid var(--accent);
    border-radius: var(--radius-small);
    background: var(--surface);
    box-shadow: 0 0 0 3px var(--accent-soft);
    font-size: 0.875rem;
    line-height: 1.4;
  }

  .field:focus-visible {
    outline: none;
  }
</style>
