<!--
  Asked before every download: the model, its format, how much of its
  precision it keeps, its size and whether it fits in memory, what to know of
  it, the licence its repository declares
  with a link to the model's page, the reminder that LibrIA's own licence
  does not cover models, and a box the user must tick before Download can be
  clicked. While the first bytes of the file are read, because Hugging Face
  did not say enough of it or its name says little of what it keeps, Download
  waits; when they show a model LibrIA
  cannot run, the reason takes the place of the licence and there is nothing
  left but to close. When they do not tell either, the dialog says so and
  the user may go on: the download checks the file itself. Like
  ConfirmDialog, the rest of the window is inert meanwhile (App.svelte); the
  focus starts on Cancel, and Escape or a click beside it cancels.
-->
<script lang="ts">
  import type { FileChoice, Quality, RemoteModelView, Verdict } from '../api'
  import { i18n } from '../i18n'
  import { formatBytes } from '../models/format'
  import { choiceName } from '../models/names'
  import { reasonText, tooLargeUnquantized, warningTexts } from '../models/verdict'

  interface Props {
    model: RemoteModelView
    file: FileChoice
    /** Whether LibrIA can run it, as far as is known. */
    verdict: Verdict
    /** How much of the model's precision it keeps, as far as is known. */
    quality: Quality | null
    /** Whether its first bytes are being read, to know more. */
    checking: boolean
    /** The free memory the hints are for; null when the system did not say. */
    availableMemory: number | null
    /** Called once the user has accepted the licence and confirmed. */
    onConfirm: () => void
    onCancel: () => void
    onOpenLink: (url: string) => void
  }

  let {
    model,
    file,
    verdict,
    quality,
    checking,
    availableMemory,
    onConfirm,
    onCancel,
    onOpenLink,
  }: Props = $props()

  const m = $derived(i18n.m.models)
  const locale = $derived(i18n.locale)
  const name = $derived(choiceName(model.repository, file))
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
    if (accepted && !checking) {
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
    <h2 id="licence-question">
      {verdict.kind === 'unusable' ? m.cannotUse(name) : m.licenceQuestion(name)}
    </h2>
    <p class="facts">
      <span>{m.formats[file.format]}</span>
      {#if quality !== null}
        <span title={m.qualityHint[quality]}>· {m.quality[quality]}</span>
      {/if}
      <span>· {formatBytes(file.sizeBytes, locale)}</span>
      {#if file.files.length > 1}
        <span>· {m.fileCount(file.files.length)}</span>
      {/if}
      {#if file.memoryFit !== null}
        <span>· {m.fit[file.memoryFit]}</span>
      {/if}
    </p>
    {#if verdict.kind === 'unusable'}
      <p class="danger">{reasonText(verdict.reason)}</p>
    {:else}
      {@render licence()}
    {/if}

    <div class="buttons">
      <button type="button" class="button" onclick={onCancel} {@attach focusCancel}>
        {verdict.kind === 'unusable' ? i18n.m.common.dismiss : m.cancel}
      </button>
      {#if verdict.kind !== 'unusable'}
        <button
          type="button"
          class="button primary"
          disabled={!accepted || checking}
          onclick={confirm}
        >
          {m.download}
        </button>
      {/if}
    </div>
  </div>
</div>

{#snippet licence()}
  {#if tooLargeUnquantized(file) && availableMemory !== null}
    <p class="danger">
      {m.tooLargeUnquantized(
        formatBytes(file.memoryNeeded, locale),
        formatBytes(availableMemory, locale),
      )}
    </p>
  {/if}
  {#each warningTexts(verdict) as warning (warning)}
    <p>{warning}</p>
  {/each}
  {#if checking}
    <p class="checking" role="status">
      <span class="spinner" aria-hidden="true"></span>
      {m.checkingFile}
    </p>
  {:else if verdict.kind === 'not_judged'}
    <p>{m.notJudgedExplanation[file.format]}</p>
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

  <label class="accept">
    <input type="checkbox" bind:checked={accepted} />
    <span>{model.licence === null ? m.acceptNoLicence : m.accept(model.licence)}</span>
  </label>
{/snippet}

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

  .checking {
    display: flex;
    align-items: center;
    gap: 0.6rem;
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
