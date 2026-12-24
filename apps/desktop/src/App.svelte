<!--
  The app's window: the top bar; below it, the list of conversations
  beside the conversation (over it on a narrow window), then the
  conversation, or the invitation to choose a model, and the field to write
  in; or, in their place, the models screen or the settings. When the app
  opened without its conversations, the reason instead. Every action goes
  through a ChatSession, a ModelsSession, a CatalogueSearch or an
  AccountSession; the Backend they use is passed in, so tests can fake it. The confirmations are asked here,
  over a window made inert meanwhile.
-->
<script lang="ts">
  import { onMount } from 'svelte'

  import { AccountSession } from './lib/account/account.svelte'
  import type { FileChoice, LocalModelView, RemoteModelView } from './lib/api'
  import type { Backend } from './lib/backend'
  import { ChatSession } from './lib/chat/session.svelte'
  import Composer from './lib/components/Composer.svelte'
  import ConfirmDialog from './lib/components/ConfirmDialog.svelte'
  import ContextNotice from './lib/components/ContextNotice.svelte'
  import ErrorBanner from './lib/components/ErrorBanner.svelte'
  import LicenceDialog from './lib/components/LicenceDialog.svelte'
  import MessageList from './lib/components/MessageList.svelte'
  import ModelEmptyState from './lib/components/ModelEmptyState.svelte'
  import ModelsView from './lib/components/ModelsView.svelte'
  import SettingsView from './lib/components/SettingsView.svelte'
  import Sidebar from './lib/components/Sidebar.svelte'
  import StartupProblem from './lib/components/StartupProblem.svelte'
  import TopBar from './lib/components/TopBar.svelte'
  import { i18n } from './lib/i18n'
  import { SidebarLayout } from './lib/layout.svelte'
  import { CatalogueSearch } from './lib/models/catalogue.svelte'
  import { formatBytes } from './lib/models/format'
  import { ModelsSession, type ModelsTab } from './lib/models/models.svelte'
  import { isApple, isNewConversationShortcut } from './lib/shortcuts'

  interface Props {
    /** The system around the screen: Tauri in the app, a fake in tests. */
    backend: Backend
  }

  let { backend }: Props = $props()

  // The backend is fixed for the life of the screen: reading it once is intended.
  // svelte-ignore state_referenced_locally
  const session = new ChatSession(backend)
  // svelte-ignore state_referenced_locally
  const models = new ModelsSession(backend)
  // svelte-ignore state_referenced_locally
  const catalogue = new CatalogueSearch(backend)
  // svelte-ignore state_referenced_locally
  const account = new AccountSession(backend, () => catalogue.accessChanged())
  const layout = new SidebarLayout()
  const apple = isApple(navigator.userAgent)

  /** The field to write in, to give it the focus. */
  let composer = $state<ReturnType<typeof Composer>>()
  /** What fills the window under the top bar. */
  let screen = $state<'chat' | 'models' | 'settings'>('chat')
  /** The screen the settings were opened from, where they go back to. */
  let beforeSettings = $state<'chat' | 'models'>('chat')
  /** The tab of the models screen. */
  let tab = $state<ModelsTab>('mine')
  /** The conversation the user asked to delete, until they confirm or cancel. */
  let deletingId = $state<string | null>(null)
  const deleting = $derived(session.conversations.find(({ id }) => id === deletingId) ?? null)
  /** The model the user asked to remove, until they confirm or cancel. */
  let removing = $state<LocalModelView | null>(null)
  /** The model the user asked to download, until they accept its licence or cancel. */
  let confirming = $state<{ model: RemoteModelView; file: FileChoice } | null>(null)
  /** Whether the user asked to delete their token, until they confirm or cancel. */
  let deletingToken = $state(false)
  const asking = $derived(
    deleting !== null || removing !== null || confirming !== null || deletingToken,
  )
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
    void start()
    return () => {
      session.dispose()
      models.dispose()
      catalogue.dispose()
    }
  })

  /** Without its conversations, the app has no library either: nothing to read. */
  async function start(): Promise<void> {
    await session.start()
    if (session.startupProblem === null) {
      await models.start()
    }
  }

  /**
   * Shows the models screen, on the tab `wanted`, My models by default:
   * Discover goes online as it opens, so only the user opens it.
   */
  function openModels(wanted: ModelsTab = 'mine'): void {
    tab = wanted
    screen = 'models'
  }

  function openSettings(): void {
    if (screen !== 'settings') {
      beforeSettings = screen
      screen = 'settings'
    }
  }

  function confirmTokenDeletion(): void {
    deletingToken = false
    void account.remove()
  }

  /** Opens the page of `repository` on Hugging Face, in the browser. */
  async function openRepositoryPage(repository: string): Promise<void> {
    await backend.openLink(await backend.repositoryPage(repository))
  }

  /** Loads `model` and goes back to the conversations, where the load shows. */
  function useModel(model: LocalModelView): void {
    screen = 'chat'
    void session.useModel(model)
  }

  function confirmRemoval(): void {
    const model = removing
    removing = null
    if (model !== null) {
      void models.remove(model)
    }
  }

  /**
   * Asks to accept the licence of `model` before downloading `file`, whose
   * first bytes are read meanwhile when they may tell more than its
   * listing.
   */
  function askDownload(model: RemoteModelView, file: FileChoice): void {
    confirming = { model, file }
    void models.check(model, file)
  }

  function confirmDownload(): void {
    const choice = confirming
    confirming = null
    if (choice !== null) {
      void models.download(choice.model, choice.file)
    }
  }

  /** What removing `model` does to its files. */
  function removalDetail(model: LocalModelView): string {
    return model.origin.kind === 'downloaded'
      ? i18n.m.models.removeDeletes(formatBytes(model.sizeBytes, i18n.locale))
      : i18n.m.models.removeForgets
  }

  function newConversation(): void {
    screen = 'chat'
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
    if (asking || event.defaultPrevented || session.startupProblem !== null) {
      return
    }
    if (isNewConversationShortcut(event, apple)) {
      event.preventDefault()
      newConversation()
    } else if (event.key === 'Escape' && screen !== 'chat') {
      event.preventDefault()
      screen = screen === 'settings' ? beforeSettings : 'chat'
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
  <div class="app" inert={asking}>
    <TopBar
      sidebarOpen={layout.open}
      onToggleSidebar={() => layout.toggle()}
      model={session.model}
      showModel={!showEmptyState}
      onChooseModel={() => openModels()}
      indicator={models.indicator}
      onOpenDownloads={() => openModels()}
      onOpenModels={() => openModels()}
      onOpenSettings={openSettings}
    />

    {#if screen === 'models'}
      <ModelsView
        {models}
        {catalogue}
        {tab}
        model={session.model}
        canChooseModel={session.canChooseModel}
        onTab={(wanted) => (tab = wanted)}
        onBack={() => (screen = 'chat')}
        onUse={useModel}
        onRemove={(model) => (removing = model)}
        onDownload={askDownload}
        onOpenLink={(url) => backend.openLink(url)}
        onOpenPage={(repository) => void openRepositoryPage(repository)}
        onOpenSettings={openSettings}
        onCopy={(text) => backend.copyText(text)}
      />
    {:else if screen === 'settings'}
      <SettingsView
        session={account}
        back={beforeSettings === 'models' ? i18n.m.settings.backToModels : i18n.m.models.back}
        onBack={() => (screen = beforeSettings)}
        onDelete={() => (deletingToken = true)}
        onOpenLink={(url) => backend.openLink(url)}
      />
    {:else}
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
              <ModelEmptyState model={session.model} onChooseModel={() => openModels()} />
            {:else if session.messages.length === 0}
              <p class="ready">{i18n.m.model.ready}</p>
            {:else}
              <MessageList
                conversation={session.openId}
                messages={session.messages}
                waiting={session.waiting}
                canEndReasoning={session.canEndReasoning}
                canContinue={session.canContinue}
                unanswered={session.unanswered}
                canRetry={session.canRetry}
                onEndReasoning={() => session.endReasoning()}
                onContinue={() => session.continueReply()}
                onRetry={() => session.retryReply()}
                onNewConversation={newConversation}
                onOpenLink={(url) => backend.openLink(url)}
                onCopy={(text) => backend.copyText(text)}
              />
            {/if}
          </main>

          <footer class="footer">
            {#if session.contextWarning !== null}
              <div class="above">
                <ContextNotice used={session.contextWarning} onNewConversation={newConversation} />
              </div>
            {/if}
            {#if session.failure !== null}
              <div class="above">
                <ErrorBanner
                  failure={session.failure}
                  advice={session.thinkingAdvice}
                  onDismiss={() => session.dismissError()}
                  onCopy={(text) => backend.copyText(text)}
                />
              </div>
            {/if}
            <Composer
              bind:this={composer}
              enabled={session.model.status === 'ready'}
              generating={session.replying}
              thinking={session.thinking}
              controls={session.thinkingControls}
              onSend={(text) => session.send(text)}
              onStop={() => session.stop()}
              onThinking={(thinking) => session.setThinking(thinking)}
            />
          </footer>
        </div>
      </div>
    {/if}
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

  {#if removing !== null}
    <ConfirmDialog
      question={i18n.m.models.removeQuestion(removing.name)}
      details={[removalDetail(removing)]}
      confirm={i18n.m.models.remove}
      cancel={i18n.m.models.cancel}
      onConfirm={confirmRemoval}
      onCancel={() => (removing = null)}
    />
  {/if}

  {#if deletingToken}
    <ConfirmDialog
      question={i18n.m.settings.deleteQuestion}
      details={[i18n.m.settings.deleteForgets, i18n.m.settings.deleteStillValid]}
      link={{
        text: i18n.m.settings.manageTokens,
        onOpen: () => {
          if (account.pages !== null) {
            void backend.openLink(account.pages.manage)
          }
        },
      }}
      confirm={i18n.m.settings.deleteToken}
      cancel={i18n.m.settings.cancel}
      onConfirm={confirmTokenDeletion}
      onCancel={() => (deletingToken = false)}
    />
  {/if}

  {#if confirming !== null}
    <LicenceDialog
      model={confirming.model}
      file={confirming.file}
      verdict={models.verdictOf(confirming.model.repository, confirming.file)}
      quality={models.qualityOf(confirming.model.repository, confirming.file)}
      checking={models.isChecking(confirming.model.repository, confirming.file)}
      availableMemory={catalogue.opened?.availableMemory ?? null}
      onConfirm={confirmDownload}
      onCancel={() => (confirming = null)}
      onOpenLink={(url) => backend.openLink(url)}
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

  .above {
    padding: 0.75rem 1.5rem 0;
  }
</style>
