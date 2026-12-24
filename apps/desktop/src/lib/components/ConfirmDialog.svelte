<!--
  Asks the user to confirm an action that cannot be undone. While it
  shows, the rest of the window is inert (App.svelte), so it is the only
  thing to click or reach with the keyboard. The focus starts on Cancel,
  so that a stray Enter loses nothing; Escape or a click beside it cancels.
-->
<script lang="ts">
  interface Props {
    /** What the user is asked, as the dialog's title. */
    question: string
    /** What will happen, one paragraph each. */
    details: readonly string[]
    /** A web page to read first, if any: the text of its link, and what opens it. */
    link?: { text: string; onOpen: () => void } | null
    /** The label of the button that goes ahead. */
    confirm: string
    /** The label of the button that gives up. */
    cancel: string
    /** Called when the user goes ahead. */
    onConfirm: () => void
    /** Called when the user gives up. */
    onCancel: () => void
  }

  let { question, details, link = null, confirm, cancel, onConfirm, onCancel }: Props = $props()

  /** Focuses Cancel as the dialog opens; gives the focus back to what had it once closed. */
  function focusCancel(button: HTMLButtonElement): () => void {
    const previous = document.activeElement
    button.focus()
    return () => {
      if (previous instanceof HTMLElement && previous.isConnected) {
        previous.focus()
      }
    }
  }

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      event.preventDefault()
      onCancel()
    }
  }

  function onBackdropClick(event: MouseEvent): void {
    if (event.target === event.currentTarget) {
      onCancel()
    }
  }
</script>

<!-- A click beside the dialog cancels; the keyboard has Escape and the Cancel button. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={onBackdropClick}>
  <div
    class="dialog"
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="confirm-question"
    aria-describedby="confirm-details"
    tabindex="-1"
    {onkeydown}
  >
    <h2 id="confirm-question">{question}</h2>
    <div id="confirm-details">
      {#each details as detail (detail)}
        <p>{detail}</p>
      {/each}
    </div>
    {#if link !== null}
      <p>
        <button type="button" class="link" onclick={link.onOpen}>
          {link.text}
          <span aria-hidden="true">↗</span>
        </button>
      </p>
    {/if}
    <div class="buttons">
      <button type="button" class="cancel" onclick={onCancel} {@attach focusCancel}>
        {cancel}
      </button>
      <button type="button" class="confirm" onclick={onConfirm}>{confirm}</button>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 20;
    display: grid;
    place-items: center;
    padding: 1rem;
    background: rgb(0 0 0 / 0.35);
  }

  .dialog {
    width: 100%;
    max-width: 26rem;
    padding: 1.25rem 1.25rem 1rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: var(--shadow);
  }

  .dialog:focus-visible {
    outline: none;
  }

  h2 {
    margin: 0 0 0.5rem;
    font-size: 1.05rem;
    font-weight: 600;
  }

  p {
    margin: 0 0 0.4rem;
    color: var(--text-muted);
    font-size: 0.9rem;
    overflow-wrap: anywhere;
  }

  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
    margin-top: 1rem;
  }

  .buttons button {
    padding: 0.45rem 1rem;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-small);
    background: none;
    font-size: 0.875rem;
    font-weight: 560;
    cursor: pointer;
  }

  .buttons .cancel:hover {
    background: var(--surface-sunken);
  }

  .buttons .confirm {
    border-color: var(--danger);
    background: var(--danger);
    color: var(--surface);
  }

  .buttons .confirm:hover {
    filter: brightness(1.1);
  }
</style>
