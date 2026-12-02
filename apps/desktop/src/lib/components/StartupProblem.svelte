<!--
  What the window shows when the app opened without its conversations:
  what could not be opened, where it is, and what the user can do. Nothing
  else works then, so it takes the whole window; only the language can
  still be changed.
-->
<script lang="ts">
  import type { StartupProblem } from '../api'
  import { i18n } from '../i18n'
  import LanguageSwitch from './LanguageSwitch.svelte'

  interface Props {
    /** What could not be opened, and where. */
    problem: StartupProblem
  }

  let { problem }: Props = $props()

  const texts = $derived(i18n.m.startup.problems[problem.problem])
</script>

<div class="page">
  <header class="top">
    <span class="brand">{i18n.m.app.name}</span>
    <LanguageSwitch />
  </header>

  <main class="problem" aria-labelledby="problem-title">
    <h1 id="problem-title">{i18n.m.startup.title}</h1>
    <p>{texts.what}</p>
    <p class="path"><code>{problem.path}</code></p>
    <p>{texts.remedy}</p>
    <p class="details">{i18n.m.startup.details}</p>
  </main>
</div>

<style>
  .page {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    height: 100%;
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 3.25rem;
    padding: 0.5rem 1.25rem;
    border-bottom: 1px solid var(--border);
  }

  .brand {
    font-weight: 600;
  }

  .problem {
    width: 100%;
    max-width: var(--column);
    margin: auto;
    padding: 2rem 1.5rem 4rem;
    overflow-y: auto;
  }

  h1 {
    margin: 0 0 1rem;
    font-size: 1.6rem;
    font-weight: 600;
    letter-spacing: -0.01em;
    line-height: 1.25;
  }

  p {
    max-width: 38rem;
    margin: 0 0 1rem;
  }

  .path code {
    font-family: var(--font-mono);
    font-size: 0.85rem;
    overflow-wrap: anywhere;
    user-select: all;
  }

  .details {
    color: var(--text-muted);
  }
</style>
