<!--
  The settings screen, in place of the conversations: for now, the user's
  Hugging Face account. Without a token, or once Hugging Face refuses it, the
  field to paste one, hidden like a password, with where to make it. With
  one, whose it is, and the buttons that check it again or delete it. The
  token leaves this screen once, for the worker, when the user saves it: it
  is never shown again. Without a system keychain nothing can be kept, and
  the field is disabled. Opening the screen sends nothing to Hugging Face.
  The confirmation of the deletion is the App's.
-->
<script lang="ts">
  import { onMount } from 'svelte'

  import type { AccountSession } from '../account/account.svelte'
  import { i18n } from '../i18n'

  interface Props {
    session: AccountSession
    /** The label of the button that goes back, which says where to. */
    back: string
    onBack: () => void
    /** Asks to confirm the deletion of the token. */
    onDelete: () => void
    onOpenLink: (url: string) => void
  }

  let { session, back, onBack, onDelete, onOpenLink }: Props = $props()

  const m = $derived(i18n.m.settings)
  const busy = $derived(session.activity !== null)
  /** Whether the user must paste a token: none is kept, or it is refused. */
  const wanting = $derived(session.account === null || session.refused)
  /** What was pasted, only until it is saved or the screen closes. */
  let token = $state('')

  /** Why what the user asked last failed, one sentence each. */
  const problem = $derived.by((): string[] => {
    const { failure } = session
    if (failure === null) {
      return []
    }
    if (failure.during !== 'save') {
      return [i18n.m.errors[failure.code]]
    }
    const why = failure.code === 'token_refused' ? m.refusedOnSave : i18n.m.errors[failure.code]
    return [why, m.notSaved]
  })

  // Not an `$effect`: what `open` reads must not make it run again.
  onMount(() => {
    void session.open()
  })

  async function save(event: SubmitEvent): Promise<void> {
    event.preventDefault()
    if (await session.save(token)) {
      token = ''
    }
  }

  function openPage(page: 'create' | 'manage'): void {
    if (session.pages !== null) {
      onOpenLink(session.pages[page])
    }
  }
</script>

<section class="settings" aria-labelledby="settings-title">
  <div class="column">
    <button type="button" class="link back" onclick={onBack}>
      <span aria-hidden="true">←</span>
      {back}
    </button>
    <h1 id="settings-title">{m.title}</h1>

    <section class="card" aria-labelledby="account-title">
      <h2 id="account-title">{m.account}</h2>
      <p>{m.accountIntro}</p>

      {#if session.activity === 'reading'}
        <p class="muted" role="status">
          <span class="spinner" aria-hidden="true"></span>
          {m.readingAccount}
        </p>
      {:else}
        {#if session.account !== null}
          {@render connected(session.account.name, session.account.readsGated)}
        {/if}
        {#if wanting}
          {@render form()}
        {/if}
        {#if problem.length > 0}
          <p class="problem" role="alert">{problem.join(' ')}</p>
        {/if}
        {#if session.account !== null}
          {@render actions()}
        {/if}
      {/if}
    </section>
  </div>
</section>

{#snippet connected(name: string, readsGated: boolean)}
  {#if session.refused}
    <p class="problem" role="alert">{m.refusedSince(name)}</p>
  {:else}
    <p class="connected">
      {m.connectedAs}
      <strong>{name}</strong>
    </p>
    {#if !readsGated}
      <p class="caution">
        {m.cannotReadGated}
        {@render pageLink('manage', m.manageTokens)}
      </p>
    {/if}
  {/if}
{/snippet}

{#snippet form()}
  {#if session.unreadable !== null}
    <div class="problem" role="alert">
      <p>{i18n.m.errors[session.unreadable]}</p>
      <!-- A keychain missing as LibrIA starts is not looked for again. -->
      {#if session.unreadable !== 'keychain_unavailable'}
        <button type="button" class="button" onclick={() => session.open()}>
          {i18n.m.models.tryAgain}
        </button>
      {/if}
    </div>
  {/if}
  <form onsubmit={save}>
    <label for="token">{m.token}</label>
    <div class="line">
      <input
        id="token"
        type="password"
        autocomplete="off"
        spellcheck="false"
        disabled={session.unreadable !== null}
        bind:value={token}
      />
      <button
        type="submit"
        class="button primary"
        disabled={busy || session.unreadable !== null || token.trim() === ''}
      >
        {m.checkAndSave}
      </button>
    </div>
  </form>
  {#if session.activity === 'saving'}
    {@render asking()}
  {/if}
  <p>
    {m.readOnly}
    {@render pageLink('create', m.createToken)}
  </p>
  <p class="muted">{m.kept}</p>
{/snippet}

{#snippet actions()}
  {#if session.activity === 'checking'}
    {@render asking()}
  {:else if session.accepted}
    <p class="muted" role="status">{m.accepted}</p>
  {/if}
  <div class="buttons">
    <button type="button" class="button" disabled={busy} onclick={() => session.check()}>
      {m.checkAgain}
    </button>
    <button type="button" class="button" disabled={busy} onclick={onDelete}>
      {m.deleteToken}
    </button>
  </div>
{/snippet}

{#snippet asking()}
  <p class="muted" role="status">
    <span class="spinner" aria-hidden="true"></span>
    {m.checking}
  </p>
{/snippet}

{#snippet pageLink(page: 'create' | 'manage', text: string)}
  <button type="button" class="link" onclick={() => openPage(page)}>
    {text}
    <span aria-hidden="true">↗</span>
  </button>
{/snippet}

<style>
  .settings {
    min-height: 0;
    overflow-y: auto;
  }

  .column {
    width: 100%;
    max-width: var(--column);
    margin: 0 auto;
    padding: 1.25rem 1.5rem 3rem;
  }

  .back {
    font-size: 0.875rem;
    text-decoration: none;
  }

  h1 {
    margin: 0.5rem 0 1rem;
    font-size: 1.5rem;
    font-weight: 600;
    letter-spacing: -0.01em;
  }

  .card {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 1.1rem 1.25rem 1.25rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    font-size: 0.9rem;
  }

  h2 {
    margin: 0;
    font-size: 1.05rem;
    font-weight: 600;
  }

  p {
    margin: 0;
  }

  .muted {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    color: var(--text-muted);
    font-size: 0.85rem;
  }

  .connected {
    font-size: 1rem;
  }

  label {
    display: block;
    margin-bottom: 0.3rem;
    font-weight: 560;
  }

  .line {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }

  input {
    flex: 1;
    min-width: 14rem;
    padding: 0.5rem 0.75rem;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-small);
    background: var(--bg);
    font-family: var(--font-mono);
    font-size: 0.875rem;
  }

  input:disabled {
    opacity: 0.55;
  }

  .problem {
    color: var(--danger);
  }

  div.problem {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 1rem;
  }

  .caution {
    padding: 0.5rem 0.75rem;
    border: 1px solid var(--border);
    border-left: 3px solid var(--warning);
    border-radius: var(--radius);
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }
</style>
