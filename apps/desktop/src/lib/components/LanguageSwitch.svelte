<!-- Switches the UI between its languages. -->
<script lang="ts">
  import { i18n, LANGUAGE_NAMES, LOCALES } from '../i18n'
</script>

<div class="switch" role="group" aria-label={i18n.m.language.label}>
  {#each LOCALES as locale (locale)}
    <button
      type="button"
      lang={locale}
      aria-label={LANGUAGE_NAMES[locale]}
      aria-pressed={i18n.locale === locale}
      onclick={() => (i18n.locale = locale)}
    >
      {locale.toUpperCase()}
    </button>
  {/each}
</div>

<style>
  .switch {
    display: inline-flex;
    padding: 2px;
    border: 1px solid var(--border);
    border-radius: 999px;
  }

  button {
    min-width: 2.4rem;
    padding: 0.15rem 0.6rem;
    border: none;
    border-radius: 999px;
    background: none;
    color: var(--text-muted);
    font-size: 0.75rem;
    font-weight: 600;
    letter-spacing: 0.06em;
    cursor: pointer;
  }

  button:hover {
    color: var(--text);
  }

  button[aria-pressed='true'] {
    background: var(--surface-sunken);
    color: var(--text);
  }
</style>
