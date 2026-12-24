<!--
  The button under a refusal of a gated repository, that leads to where the
  user gets access: LibrIA's settings for the token of their account, or the
  model's page for its terms. Nothing for any other failure.
-->
<script lang="ts">
  import type { ErrorCode } from '../api'
  import { accessRemedy } from '../account/access'
  import { i18n } from '../i18n'

  interface Props {
    /** Why the repository was refused, or anything else that failed. */
    code: ErrorCode
    /** Opens LibrIA's settings. */
    onOpenSettings: () => void
    /** Opens the model's page on Hugging Face. */
    onOpenPage: () => void
  }

  let { code, onOpenSettings, onOpenPage }: Props = $props()

  const m = $derived(i18n.m.models)
  const remedy = $derived(accessRemedy(code))
</script>

{#if remedy === 'settings'}
  <button type="button" class="button" onclick={onOpenSettings}>{m.openSettings}</button>
{:else if remedy === 'model_page'}
  <button type="button" class="button" onclick={onOpenPage}>
    {m.readTerms}
    <span aria-hidden="true">↗</span>
  </button>
{/if}
