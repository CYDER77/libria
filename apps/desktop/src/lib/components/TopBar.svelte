<!--
  The thin bar at the top: the button that shows or hides the list of
  conversations, the app's logo and name, the model in use with a button to change
  it, how the downloads go, the buttons to the models and settings screens,
  and the language switch.
-->
<script lang="ts">
  import type { ModelState } from '../chat/session.svelte'
  import { i18n } from '../i18n'
  import { formatPercent } from '../models/format'
  import type { Indicator } from '../models/models.svelte'
  import Brand from './Brand.svelte'
  import LanguageSwitch from './LanguageSwitch.svelte'

  interface Props {
    /** Whether the list of conversations shows. */
    sidebarOpen: boolean
    /** Shows the list of conversations if hidden, hides it if shown. */
    onToggleSidebar: () => void
    /** Where the model stands, shown next to the app's name. */
    model: ModelState
    /** Whether to show the model: not while the empty state shows it. */
    showModel: boolean
    /** Opens the models screen, to choose another model. */
    onChooseModel: () => void
    /** What to say of the downloads; null for nothing. */
    indicator: Indicator | null
    /** Opens the models screen on the downloads. */
    onOpenDownloads: () => void
    /** Opens the models screen. */
    onOpenModels: () => void
    /** Opens the settings screen. */
    onOpenSettings: () => void
  }

  let {
    sidebarOpen,
    onToggleSidebar,
    model,
    showModel,
    onChooseModel,
    indicator,
    onOpenDownloads,
    onOpenModels,
    onOpenSettings,
  }: Props = $props()

  const percent = $derived(
    indicator?.kind === 'progress' ? formatPercent(indicator.fraction, i18n.locale) : '',
  )
</script>

<header class="top">
  <button
    type="button"
    class="toggle"
    aria-label={i18n.m.conversations.list}
    title={i18n.m.conversations.list}
    aria-expanded={sidebarOpen}
    aria-controls="sidebar"
    onclick={onToggleSidebar}
  >
    <svg viewBox="0 0 18 18" width="18" height="18" aria-hidden="true">
      <rect x="2" y="3" width="14" height="12" rx="2" fill="none" stroke="currentColor" stroke-width="1.4" />
      <path d="M7 3v12" stroke="currentColor" stroke-width="1.4" />
    </svg>
  </button>
  <Brand />

  <div class="model">
    {#if showModel}
      {#if model.status === 'ready'}
        <span class="ready-mark" aria-hidden="true"></span>
        <span class="model-name" title={model.file}>{model.file}</span>
      {:else if model.status === 'loading'}
        <span class="spinner" aria-hidden="true"></span>
        <span class="model-name" role="status">{i18n.m.model.loading(model.file)}</span>
      {:else}
        <span class="model-name muted">{i18n.m.model.none}</span>
      {/if}
      <button type="button" class="quiet" onclick={onChooseModel}>
        {model.status === 'none' ? i18n.m.model.choose : i18n.m.model.change}
      </button>
    {/if}
  </div>

  {#if indicator?.kind === 'progress'}
    <button
      type="button"
      class="quiet indicator"
      aria-label={i18n.m.models.indicator(percent)}
      title={i18n.m.models.indicator(percent)}
      onclick={onOpenDownloads}
    >
      <span aria-hidden="true">↓</span>
      {percent}
    </button>
  {:else if indicator?.kind === 'failed'}
    <button
      type="button"
      class="quiet indicator failed"
      aria-label={i18n.m.models.indicatorFailed}
      title={i18n.m.models.indicatorFailed}
      onclick={onOpenDownloads}
    >
      <span aria-hidden="true">↓ !</span>
    </button>
  {/if}
  <button type="button" class="quiet" onclick={onOpenModels}>{i18n.m.models.open}</button>
  <button type="button" class="quiet" onclick={onOpenSettings}>{i18n.m.settings.open}</button>

  <LanguageSwitch />
</header>

<style>
  .top {
    display: flex;
    align-items: center;
    gap: 1.25rem;
    min-height: 3.25rem;
    padding: 0.5rem 1.25rem 0.5rem 0.75rem;
    border-bottom: 1px solid var(--border);
  }

  .toggle {
    display: grid;
    flex: none;
    place-items: center;
    width: 2rem;
    height: 2rem;
    margin-right: -0.75rem;
    border: none;
    border-radius: var(--radius-small);
    background: none;
    color: var(--text-muted);
    cursor: pointer;
  }

  .toggle:hover {
    background: var(--surface-sunken);
    color: var(--text);
  }

  .model {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 0.6rem;
    min-width: 0;
    overflow: hidden;
    color: var(--text-muted);
    font-size: 0.875rem;
  }

  .model-name {
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: 0.8rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .muted {
    font-family: var(--font-ui);
  }

  .ready-mark {
    flex: none;
    width: 0.45rem;
    height: 0.45rem;
    border-radius: 50%;
    background: var(--accent);
  }

  .quiet {
    flex: none;
    padding: 0.2rem 0.65rem;
    border: 1px solid var(--border);
    border-radius: var(--radius-small);
    background: none;
    color: var(--text);
    font-size: 0.8rem;
    cursor: pointer;
  }

  .quiet:hover:not(:disabled) {
    border-color: var(--border-strong);
    background: var(--surface-sunken);
  }

  .quiet:disabled {
    color: var(--text-muted);
    cursor: default;
  }

  .indicator {
    margin-right: -0.75rem;
    font-variant-numeric: tabular-nums;
  }

  .failed {
    border-color: var(--danger-border);
    color: var(--danger);
  }

  /* Down to the narrowest window (400 px), every button stays in reach. */
  @media (max-width: 35rem) {
    .top {
      gap: 0.35rem;
      padding: 0.5rem;
    }

    .toggle,
    .indicator {
      margin-right: 0;
    }

    .quiet {
      padding: 0.2rem 0.45rem;
    }
  }
</style>
