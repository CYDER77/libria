<!--
  What the model in use runs with: the window opened for it, shortened when
  the memory lacks, its longest reply, and how it picks its words, each
  value with who chose it.
-->
<script lang="ts">
  import type { ModelSettings } from '../api'
  import { i18n } from '../i18n'
  import { formatNumber } from '../models/format'

  interface Props {
    settings: ModelSettings
  }

  let { settings }: Props = $props()

  const m = $derived(i18n.m.models)
  const shown = (value: number) => formatNumber(value, i18n.locale)

  /** The setting's name, its value, and what is worth knowing of it. */
  const rows = $derived.by((): [string, string, string | null][] => {
    const { contextTokens, trainedTokens, replyTokens, sampling } = settings
    const shortened = trainedTokens !== null && contextTokens < trainedTokens
    return [
      [
        m.contextWindow,
        m.tokens(shown(contextTokens)),
        shortened ? m.shortened(shown(trainedTokens)) : null,
      ],
      [m.longestReply, m.tokens(shown(replyTokens)), null],
      ...sampling.map(({ setting, value, source }): [string, string, string] => [
        m.settings[setting],
        shown(value),
        m.sources[source],
      ]),
    ]
  })
</script>

<div class="settings" role="group" aria-label={m.runsWith}>
  <dl>
    {#each rows as [name, value, note] (name)}
      <dt>{name}</dt>
      <dd>
        {value}{#if note !== null}<span class="note">{` · ${note}`}</span>{/if}
      </dd>
    {/each}
  </dl>
</div>

<style>
  .settings {
    flex-basis: 100%;
    padding-top: 0.5rem;
    border-top: 1px solid var(--border);
    font-size: 0.8rem;
  }

  dl {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 0.15rem 1rem;
    margin: 0;
  }

  dt,
  .note {
    color: var(--text-muted);
  }

  dd {
    margin: 0;
  }
</style>
