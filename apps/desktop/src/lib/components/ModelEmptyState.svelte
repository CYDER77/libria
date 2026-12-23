<!--
  What the window shows before any model is loaded: the logo, an invitation
  to choose one, which opens the models screen, then the load in progress.
-->
<script lang="ts">
  import type { ModelState } from '../chat/session.svelte'
  import { i18n } from '../i18n'
  import Logo from './Logo.svelte'

  interface Props {
    /** Where the model stands: none yet, or loading. */
    model: ModelState
    /** Opens the models screen, to download or choose a model. */
    onChooseModel: () => void
  }

  let { model, onChooseModel }: Props = $props()
</script>

<section class="empty" aria-labelledby="empty-title">
  <div class="logo"><Logo size={64} /></div>
  <h1 id="empty-title">{i18n.m.model.emptyTitle}</h1>
  <p class="lead">{i18n.m.model.emptyBody}</p>

  {#if model.status === 'loading'}
    <p class="loading" role="status">
      <span class="spinner" aria-hidden="true"></span>
      {i18n.m.model.loading(model.file)}
    </p>
  {:else}
    <button type="button" class="primary" onclick={onChooseModel}>{i18n.m.model.choose}</button>
  {/if}
</section>

<style>
  .empty {
    display: flex;
    flex: 1;
    flex-direction: column;
    align-items: flex-start;
    justify-content: center;
    width: 100%;
    max-width: var(--column);
    margin: 0 auto;
    padding: 2rem 1.5rem 4rem;
  }

  .logo {
    margin-bottom: 1.5rem;
  }

  h1 {
    margin: 0 0 0.6rem;
    font-size: 1.6rem;
    font-weight: 600;
    letter-spacing: -0.01em;
    line-height: 1.25;
  }

  .lead {
    max-width: 34rem;
    margin: 0 0 1.75rem;
    color: var(--text-muted);
  }

  .primary {
    padding: 0.7rem 1.3rem;
    border: none;
    border-radius: var(--radius);
    background: var(--accent);
    color: var(--accent-contrast);
    font-weight: 560;
    cursor: pointer;
  }

  .primary:hover {
    background: var(--accent-hover);
  }

  .loading {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    min-height: 2.9rem;
    margin: 0;
    color: var(--text-muted);
    font-family: var(--font-mono);
    font-size: 0.85rem;
  }
</style>
