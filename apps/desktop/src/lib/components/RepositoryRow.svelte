<!--
  A repository of the catalogue in a list, to open: its name, its formats,
  its author, its downloads, its licence and its architecture. One LibrIA
  cannot use is greyed, with the reason, and still opens; one nothing is
  known of is marked, and a gated one that only opening tells the access to.
-->
<script lang="ts">
  import type { RemoteModelView } from '../api'
  import { i18n } from '../i18n'
  import { formatCount } from '../models/format'
  import { architectureNames, offerProblems, repositoryStanding } from '../models/verdict'

  interface Props {
    model: RemoteModelView
    onOpen: () => void
  }

  let { model, onOpen }: Props = $props()

  const m = $derived(i18n.m.models)
  const standing = $derived(repositoryStanding(model))
</script>

<button type="button" class="result" class:unusable={standing === 'unusable'} onclick={onOpen}>
  <span class="title">
    <span class="name">{model.repository}</span>
    {#each model.offers as { format } (format)}
      <span class="badge">{m.formats[format]}</span>
    {/each}
    {#if standing === 'not_judged' && model.gated}
      <span class="badge" title={m.gatedToOpen}>{m.gated}</span>
    {:else if standing === 'not_judged'}
      <span class="badge" title={m.notJudgedHint}>{m.notJudged}</span>
    {/if}
  </span>
  <span class="meta">
    <span>{m.by(model.author)}</span>
    <span>· {m.downloads(formatCount(model.downloads, i18n.locale))}</span>
    <span>· {model.licence ?? m.noLicence}</span>
    {#each architectureNames(model) as name (name)}
      <span>· {name}</span>
    {/each}
  </span>
  {#each offerProblems(model) as problem (problem)}
    <span class="reason">{problem}</span>
  {/each}
</button>

<style>
  .result {
    display: flex;
    flex-direction: column;
    gap: 0.1rem;
    width: 100%;
    padding: 0.65rem 1rem;
    border: none;
    background: none;
    text-align: left;
    cursor: pointer;
  }

  .result:hover {
    background: var(--surface-sunken);
  }

  .title {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
  }

  .name {
    font-weight: 560;
    overflow-wrap: anywhere;
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.35rem;
    color: var(--text-muted);
    font-size: 0.8rem;
  }

  /* Greyed, and still legible: the reason is there to be read. */
  .unusable .title {
    opacity: 0.55;
  }

  .reason {
    color: var(--text-muted);
    font-size: 0.8rem;
    font-style: italic;
  }
</style>
