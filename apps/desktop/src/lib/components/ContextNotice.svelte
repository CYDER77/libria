<!--
  Says that the conversation nearly fills the model's window, before a reply
  is cut, and offers to start another one.
-->
<script lang="ts">
  import type { ContextUse } from '../api'
  import { i18n } from '../i18n'
  import { formatNumber } from '../models/format'

  interface Props {
    used: ContextUse
    onNewConversation: () => void
  }

  let { used, onNewConversation }: Props = $props()

  const shown = (value: number) => formatNumber(value, i18n.locale)
</script>

<div class="notice" role="status" aria-label={i18n.m.chat.windowNotice}>
  <p>{i18n.m.chat.nearlyFull(shown(used.tokens), shown(used.window))}</p>
  <button type="button" class="button" onclick={onNewConversation}>
    {i18n.m.conversations.new}
  </button>
</div>

<style>
  .notice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 0.75rem;
    max-width: var(--column);
    margin: 0 auto;
    padding: 0.5rem 0.6rem 0.5rem 1rem;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius);
    background: var(--surface);
    font-size: 0.875rem;
  }

  p {
    flex: 1;
    min-width: 16rem;
    margin: 0;
    color: var(--warning);
  }
</style>
