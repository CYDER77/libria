<!--
  Bare test page: pick a model, chat with it, stop a reply. It exercises the
  four commands; the real UI design comes later.
-->
<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog'

  import {
    errorCode,
    getConversation,
    loadModel,
    sendMessage,
    stopGeneration,
    type ErrorCode,
    type MessageView,
  } from './lib/api'
  import { m } from './lib/i18n'

  let messages = $state<MessageView[]>([])
  let modelStatus = $state(m.model.none)
  let loading = $state(false)
  let replying = $state(false)
  /** The message being answered, shown until the conversation is reloaded. */
  let pending = $state<string | null>(null)
  /** The reply streamed so far. */
  let draft = $state('')
  let input = $state('')
  let error = $state<ErrorCode | null>(null)

  function fileName(path: string): string {
    return path.split(/[\\/]/).pop() ?? path
  }

  async function chooseModel() {
    const path = await open({
      multiple: false,
      directory: false,
      filters: [{ name: m.model.fileFilter, extensions: ['gguf'] }],
    })
    if (path === null) {
      return
    }
    error = null
    loading = true
    modelStatus = m.model.loading(fileName(path))
    try {
      await loadModel(path)
      modelStatus = m.model.loaded(fileName(path))
    } catch (rejection) {
      error = errorCode(rejection)
      modelStatus = m.model.none
    } finally {
      loading = false
    }
  }

  async function send(event: SubmitEvent) {
    event.preventDefault()
    error = null
    pending = input
    input = ''
    draft = ''
    replying = true
    // Ignores any chunk that would arrive after the reply has ended.
    let streaming = true
    try {
      await sendMessage(pending, (chunk) => {
        if (streaming) {
          draft += chunk
        }
      })
    } catch (rejection) {
      error = errorCode(rejection)
    } finally {
      streaming = false
      replying = false
      await reloadConversation()
      pending = null
      draft = ''
    }
  }

  /** The worker's conversation is the reference: it replaces what was streamed. */
  async function reloadConversation() {
    try {
      messages = (await getConversation()).messages
    } catch (rejection) {
      error = errorCode(rejection)
    }
  }
</script>

<main>
  <header>
    <button onclick={chooseModel} disabled={loading || replying}>{m.model.choose}</button>
    <span>{modelStatus}</span>
  </header>

  <ol>
    {#each messages as message, index (index)}
      <li>
        <strong>{message.role === 'user' ? m.chat.you : m.chat.assistant}</strong>
        <p>{message.text}</p>
        {#if message.interrupted}<em>{m.chat.interrupted}</em>{/if}
      </li>
    {/each}
    {#if pending !== null}
      <li>
        <strong>{m.chat.you}</strong>
        <p>{pending}</p>
      </li>
      <li>
        <strong>{m.chat.assistant}</strong>
        <p>{draft}</p>
      </li>
    {/if}
  </ol>

  {#if error !== null}
    <p role="alert">{m.errors[error]}</p>
  {/if}

  <form onsubmit={send}>
    <textarea bind:value={input} placeholder={m.chat.placeholder} rows="3"></textarea>
    <button type="submit" disabled={loading || replying}>{m.chat.send}</button>
    <button type="button" onclick={stopGeneration} disabled={!replying}>{m.chat.stop}</button>
  </form>
</main>

<style>
  main {
    max-width: 50rem;
    margin: 0 auto;
    font-family: system-ui, sans-serif;
  }
  p {
    white-space: pre-wrap;
  }
  textarea {
    width: 100%;
  }
</style>
