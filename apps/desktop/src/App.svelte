<!--
  The chat screen: the top bar; below it, the list of conversations beside
  the conversation (over it on a narrow window); then the conversation, or
  the invitation to choose a model, and the field to write in. When the app
  opened without its conversations, the reason instead. Every action goes
  through a ChatSession; the Backend it uses is passed in, so tests can
  fake it.
-->
<script lang="ts">
  import { onMount } from 'svelte'

  import type { Backend } from './lib/backend'
  import { ChatSession } from './lib/chat/session.svelte'
  import Composer from './lib/components/Composer.svelte'
  import ConfirmDialog from './lib/components/ConfirmDialog.svelte'
  import ErrorBanner from './lib/components/ErrorBanner.svelte'
  import MessageList from './lib/components/MessageList.svelte'
  import ModelEmptyState from './lib/components/ModelEmptyState.svelte'
  import Sidebar from './lib/components/Sidebar.svelte'
  import StartupProblem from './lib/components/StartupProblem.svelte'
  import TopBar from './lib/components/TopBar.svelte'
  import { i18n } from './lib/i18n'
  import { SidebarLayout } from './lib/layout.svelte'
  import { isApple, isNewConversationShortcut } from './lib/shortcuts'

  interface Props {
    /** The system around the screen: Tauri in the app, a fake in tests. */
    backend: Backend
  }

  let { backend }: Props = $props()

  // The backend is fixed for the life of the screen: reading it once is intended.
  // svelte-ignore state_referenced_locally
  const session = new ChatSession(backend)
  const layout = new SidebarLayout()
  const apple = isApple(navigator.userAgent)

  /** The field to write in, to give it the focus. */
  let composer = $state<ReturnType<typeof Composer>>()
  /** The conversation the user asked to delete, until they confirm or cancel. */
  let deletingId = $state<string | null>(null)
  const deleting = $derived(session.conversations.find(({ id }) => id === deletingId) ?? null)
  // Taken again each time the list changes, so that "today" follows the date.
  const now = $derived.by(() => {
    void session.conversations
    return new Date()
  })

  const showEmptyState = $derived(
    session.messages.length === 0 && session.model.status !== 'ready',
  )

  // Not an `$effect`: what `start` reads must not make it run again.
  onMount(() => {
    void session.start()
    return () => session.dispose()
  })

  function newConversation(): void {
    session.newConversation()
    layout.dismiss()
    composer?.focus()
  }

  function openConversation(id: string): void {
    void session.openConversation(id)
    if (layout.narrow) {
      // The sidebar, and the row that had the focus, are going away.
      layout.dismiss()
      composer?.focus()
    }
  }

  function confirmDeletion(): void {
    const id = deletingId
    deletingId = null
    if (id !== null) {
      void session.deleteConversation(id)
    }
  }

  function onkeydown(event: KeyboardEvent): void {
    // A field or the dialog that handled the key (Escape) keeps it; and
    // without its conversations, the app has nothing to start.
    if (deleting !== null || event.defaultPrevented || session.startupProblem !== null) {
      return
    }
    if (isNewConversationShortcut(event, apple)) {
      event.preventDefault()
      newConversation()
    } else if (event.key === 'Escape' && layout.narrow && layout.open) {
      event.preventDefault()
      layout.dismiss()
    }
  }
</script>

<svelte:window {onkeydown} />

{#if session.startupProblem !== null}
  <StartupProblem problem={session.startupProblem} />
{:else}
  <!-- `inert`: while the dialog asks, nothing else can be clicked or focused. -->
  <div class="app" inert={deleting !== null}>
    <TopBar
      sidebarOpen={layout.open}
      onToggleSidebar={() => layout.toggle()}
      model={session.model}
      showModel={!showEmptyState}
      canChooseModel={session.canChooseModel}
      onChooseModel={() => session.chooseModel()}
    />

    <div class="body" class:narrow={layout.narrow}>
      {#if layout.open}
        {#if layout.narrow}
          <!-- A click beside the sidebar closes it; the keyboard has Escape. -->
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div class="scrim" onclick={() => layout.dismiss()}></div>
        {/if}
        <div class="side">
          <Sidebar
            conversations={session.conversations}
            openId={session.openId}
            {now}
            {apple}
            grabFocus={layout.narrow}
            onNew={newConversation}
            onOpen={openConversation}
            onRename={(id, title) => session.renameConversation(id, title)}
            onDelete={(conversation) => (deletingId = conversation.id)}
          />
        </div>
      {/if}

      <!-- Covered by the sidebar on a narrow window: out of reach meanwhile. -->
      <div class="chat" inert={layout.narrow && layout.open}>
        <main class="main">
          {#if showEmptyState}
            <ModelEmptyState model={session.model} onChooseModel={() => session.chooseModel()} />
          {:else if session.messages.length === 0}
            <p class="ready">{i18n.m.model.ready}</p>
          {:else}
            <MessageList
              conversation={session.openId}
              messages={session.messages}
              waiting={session.waiting}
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
            bind:this={composer}
            enabled={session.model.status === 'ready'}
            generating={session.replying}
            onSend={(text) => session.send(text)}
            onStop={() => session.stop()}
          />
        </footer>
      </div>
    </div>
  </div>

  {#if deleting !== null}
    <ConfirmDialog
      question={i18n.m.conversations.deleteQuestion}
      details={[
        i18n.m.conversations.deleteForGood(deleting.title ?? i18n.m.conversations.untitled),
        ...(deleting.state === 'idle' ? [] : [i18n.m.conversations.deleteStopsReply]),
      ]}
      confirm={i18n.m.conversations.confirmDelete}
      cancel={i18n.m.conversations.cancel}
      onConfirm={confirmDeletion}
      onCancel={() => (deletingId = null)}
    />
  {/if}
{/if}

<style>
  .app {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    height: 100%;
  }

  .body {
    position: relative;
    display: flex;
    min-height: 0;
  }

  .side {
    flex: none;
    min-height: 0;
  }

  /* On a narrow window the sidebar covers the conversation, over a veil. */
  .narrow .side {
    position: absolute;
    inset: 0 auto 0 0;
    z-index: 10;
    box-shadow: var(--shadow);
  }

  .scrim {
    position: absolute;
    inset: 0;
    z-index: 10;
    background: rgb(0 0 0 / 0.3);
  }

  .chat {
    display: grid;
    flex: 1;
    grid-template-rows: minmax(0, 1fr) auto;
    min-width: 0;
  }

  .main {
    display: flex;
    flex-direction: column;
    min-height: 0;
    /* The conversation lays itself out by its own width, not the window's:
       the sidebar takes part of it (see MessageList and MessageItem). */
    container: chat / inline-size;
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
