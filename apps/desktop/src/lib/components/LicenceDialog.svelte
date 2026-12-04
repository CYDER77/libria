<!--
  Asked before every download: the model, its format, its size and whether
  it fits in memory, the licence its repository declares with a link to
  the model's page, the reminder that LibrIA's own licence does not cover
  models, and a box the user must tick before Download can be clicked. A
  repository with restricted access gets a warning: the download will
  likely be refused. So do an unquantized model too large for the free
  memory and a model LibrIA cannot chat with, as on the repository's
  page: the user may still download them. Like ConfirmDialog, the rest of the window is inert meanwhile
  (App.svelte); the focus starts on Cancel, and Escape or a click beside it
  cancels.
-->
<script lang="ts">
  import type { FileChoice, RemoteModelView } from '../api'
  import { i18n } from '../i18n'
  import { formatBytes } from '../models/format'
  import { choiceName } from '../models/names'
  import { architectureWarning, tooLargeUnquantized } from '../models/warnings'

  interface Props {
    model: RemoteModelView
    file: FileChoice
    /** The free memory the hints are for; null when the system did not say. */
    availableMemory: number | null
    /** Called once the user has accepted the licence and confirmed. */
    onConfirm: () => void
    onCancel: () => void
    onOpenLink: (url: string) => void
  }

  let { model, file, availableMemory, onConfirm, onCancel, onOpenLink }: Props = $props()

  const m = $derived(i18n.m.models)
  const locale = $derived(i18n.locale)
  const cannotChat = $derived(architectureWarning(model, file, m))
  let accepted = $state(false)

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

  function confirm(): void {
    if (accepted) {
      onConfirm()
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
    aria-labelledby="licence-question"
    tabindex="-1"
    {onkeydown}
  >
    <h2 id="licence-question">{m.licenceQuestion(choiceName(model.repository, file))}</h2>
    <p class="facts">
      <span>{m.formats[file.format]}</span>
      <span>· {formatBytes(file.sizeBytes, locale)}</span>
      {#if file.files.length > 1}
        <span>· {m.fileCount(file.files.length)}</span>
      {/if}
      {#if file.memoryFit !== null}
        <span>· {m.fit[file.memoryFit]}</span>
      {/if}
    </p>
    {#if tooLargeUnquantized(file) && availableMemory !== null}
      <p class="danger">
        {m.tooLargeUnquantized(
          formatBytes(file.memoryNeeded, locale),
          formatBytes(availableMemory, locale),
        )}
      </p>
    {/if}
    {#if cannotChat !== null}
      <p class="danger">{cannotChat}</p>
    {/if}

    {#if model.licence !== null}
      <p>
        <strong>{m.licenceIs(model.licence)}</strong> —
        <button type="button" class="link" onclick={() => onOpenLink(model.pageUrl)}>
          {m.readLicence}
        </button>
        <span aria-hidden="true">↗</span>
      </p>
    {:else}
      <p>
        {m.noLicenceDeclared}
        <button type="button" class="link" onclick={() => onOpenLink(model.pageUrl)}>
          {m.readPage}
        </button>
        <span aria-hidden="true">↗</span>
      </p>
    {/if}
    <p>{m.notCovered}</p>
    {#if model.gated}
      <p class="warning">{m.gatedWarning}</p>
    {/if}

    <label class="accept">
      <input type="checkbox" bind:checked={accepted} />
      <span>{model.licence === null ? m.acceptNoLicence : m.accept(model.licence)}</span>
    </label>

    <div class="buttons">
      <button type="button" class="button" onclick={onCancel} {@attach focusCancel}>
        {m.cancel}
      </button>
      <button type="button" class="button primary" disabled={!accepted} onclick={confirm}>
        {m.download}
      </button>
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
    max-width: 30rem;
    max-height: 100%;
    overflow-y: auto;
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
    margin: 0 0 0.25rem;
    font-size: 1.05rem;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  p {
    margin: 0 0 0.6rem;
    color: var(--text-muted);
    font-size: 0.9rem;
    overflow-wrap: anywhere;
  }

  strong {
    color: var(--text);
    font-weight: 600;
  }

  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
  }

  .danger {
    padding: 0.5rem 0.75rem;
    border: 1px solid var(--danger-border);
    border-left: 3px solid var(--danger);
    border-radius: var(--radius);
    background: var(--danger-bg);
    color: var(--danger);
    font-weight: 500;
  }

  .warning {
    color: var(--warning);
  }

  .accept {
    display: flex;
    align-items: flex-start;
    gap: 0.6rem;
    margin-top: 0.9rem;
    font-size: 0.9rem;
    cursor: pointer;
  }

  .accept input {
    flex: none;
    margin: 0.3rem 0 0;
    accent-color: var(--accent);
  }

  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
    margin-top: 1rem;
  }
</style>
