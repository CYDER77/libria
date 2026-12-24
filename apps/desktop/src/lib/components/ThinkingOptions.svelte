<!--
  How the model loaded thinks before its next replies: whether, how hard and
  how long. Only what the model obeys is offered; nothing when it obeys
  nothing.
-->
<script lang="ts">
  import type { ReasoningEffort, ReasoningLimit, ThinkingChoice, ThinkingControls } from '../api'
  import { effortAsked, thinks } from '../chat/thinking'
  import { i18n } from '../i18n'
  import { formatNumber } from '../models/format'

  interface Props {
    /** The user's choice, in the conversation on screen. */
    choice: ThinkingChoice
    /** What the model obeys. */
    controls: ThinkingControls
    /** Called with the whole choice, once the user changed a part of it. */
    onChange: (choice: ThinkingChoice) => void
  }

  let { choice, controls, onChange }: Props = $props()

  const thinking = $derived(thinks(choice, controls))
  /** With a single level, there is nothing to choose. */
  const efforts = $derived(thinking && controls.efforts.length > 1 ? controls.efforts : [])
  const limits = $derived(thinking ? controls.limits : [])

  const tokens = $derived(limits.find(({ limit }) => limit === choice.limit)?.tokens)
</script>

{#if controls.canBeTurnedOff || efforts.length > 0 || limits.length > 0}
  <div class="options">
    {#if controls.canBeTurnedOff}
      <label class="thinking">
        <input
          type="checkbox"
          role="switch"
          checked={choice.enabled}
          onchange={(event) => onChange({ ...choice, enabled: event.currentTarget.checked })}
        />
        {i18n.m.chat.reasoning}
      </label>
    {:else}
      <span>{i18n.m.chat.reasoning}</span>
    {/if}
    {#if efforts.length > 0}
      <select
        aria-label={i18n.m.chat.effort}
        title={i18n.m.chat.effortHint}
        value={effortAsked(choice, controls)}
        onchange={(event) =>
          onChange({ ...choice, effort: event.currentTarget.value as ReasoningEffort })}
      >
        {#each efforts as level (level)}
          <option value={level}>{i18n.m.chat.efforts[level]}</option>
        {/each}
      </select>
    {/if}
    {#if tokens !== undefined}
      <select
        aria-label={i18n.m.chat.limit}
        title={i18n.m.chat.limitHint(formatNumber(tokens, i18n.locale))}
        value={choice.limit}
        onchange={(event) =>
          onChange({ ...choice, limit: event.currentTarget.value as ReasoningLimit })}
      >
        {#each limits as { limit } (limit)}
          <option value={limit}>{i18n.m.chat.limits[limit]}</option>
        {/each}
      </select>
    {/if}
  </div>
{/if}

<style>
  /* On one line: the hint beside it wraps first, then it, in a narrow window. */
  .options {
    display: flex;
    flex: 0 1 auto;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 0.35rem 0.6rem;
  }

  /* Drawn here, arrow included: the system's own menus ignore the app's colours. */
  select {
    appearance: none;
    padding: 0.15rem 1.15rem 0.15rem 0.45rem;
    background:
      linear-gradient(45deg, transparent 50%, currentcolor 50%) right 0.6rem center / 0.25rem
        0.25rem no-repeat,
      linear-gradient(-45deg, transparent 50%, currentcolor 50%) right 0.35rem center / 0.25rem
        0.25rem no-repeat,
      var(--surface);
    border: 1px solid var(--border-strong);
    border-radius: 6px;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }

  select:hover {
    color: var(--text);
  }

  .thinking {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 0.4rem;
    cursor: pointer;
  }

  .thinking input {
    position: relative;
    width: 1.7rem;
    height: 0.95rem;
    margin: 0;
    appearance: none;
    background: var(--border-strong);
    border-radius: 1rem;
    cursor: pointer;
    transition: background-color 120ms ease;
  }

  .thinking input::before {
    content: '';
    position: absolute;
    inset: 0.125rem auto auto 0.125rem;
    width: 0.7rem;
    height: 0.7rem;
    background: var(--surface);
    border-radius: 50%;
    transition: transform 120ms ease;
  }

  .thinking input:checked {
    background: var(--accent);
  }

  .thinking input:checked::before {
    transform: translateX(0.75rem);
  }
</style>
