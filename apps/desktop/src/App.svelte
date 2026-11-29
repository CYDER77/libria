<!--
  The chat screen: top bar, then the conversation (or the invitation to
  choose a model), then the field to write in. Every action goes through
  a ChatSession; the Backend it uses is passed in, so tests can fake it.
-->
<script lang="ts">
  import type { Backend } from './lib/backend'
  import { ChatSession } from './lib/chat/session.svelte'
  import Composer from './lib/components/Composer.svelte'
  import ErrorBanner from './lib/components/ErrorBanner.svelte'
  import MessageList from './lib/components/MessageList.svelte'
  import ModelEmptyState from './lib/components/ModelEmptyState.svelte'
  import TopBar from './lib/components/TopBar.svelte'
  import { i18n } from './lib/i18n'

  interface Props {
    /** The system around the screen: Tauri in the app, a fake in tests. */
    backend: Backend
  }

  let { backend }: Props = $props()

  // The backend is fixed for the life of the screen: reading it once is intended.
  // svelte-ignore state_referenced_locally
  const session = new ChatSession(backend)

  const showEmptyState = $derived(
    session.messages.length === 0 && session.model.status !== 'ready',
  )
</script>

<div class="app">
  <TopBar
    model={session.model}
    showModel={!showEmptyState}
    canChooseModel={session.canChooseModel}
    onChooseModel={() => session.chooseModel()}
  />

  <main class="main">
    {#if showEmptyState}
      <ModelEmptyState model={session.model} onChooseModel={() => session.chooseModel()} />
    {:else if session.messages.length === 0}
      <p class="ready">{i18n.m.model.ready}</p>
    {:else}
      <MessageList
        messages={session.messages}
        onOpenLink={(url) => backend.openLink(url)}
        onCopy={(text) => backend.copyText(text)}
      />
    {/if}
  </main>

  <footer class="footer">
    {#if session.error !== null}
      <div class="error">
        <ErrorBanner code={session.error} onDismiss={() => session.dismissError()} />
      </div>
    {/if}
    <Composer
      enabled={session.model.status === 'ready'}
      generating={session.generating}
      onSend={(text) => session.send(text)}
      onStop={() => session.stop()}
    />
  </footer>
</div>

<style>
  .app {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    height: 100%;
  }

  .main {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  .ready {
    width: 100%;
    max-width: var(--column);
    margin: auto;
    padding: 0 1.5rem;
    color: var(--text-muted);
  }

  .error {
    padding: 0.75rem 1.5rem 0;
  }
</style>
