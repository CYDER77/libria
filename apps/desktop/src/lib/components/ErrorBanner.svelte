<!-- The last failure, translated, above the field; the user can close it. -->
<script lang="ts">
  import type { ErrorCode } from '../api'
  import { i18n } from '../i18n'

  interface Props {
    /** The failure to show, as the code a command rejected with. */
    code: ErrorCode
    /** Called when the user closes the banner. */
    onDismiss: () => void
  }

  let { code, onDismiss }: Props = $props()
</script>

<div class="banner" role="alert">
  <p>{i18n.m.errors[code]}</p>
  <button type="button" aria-label={i18n.m.common.dismiss} onclick={onDismiss}>
    <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
      <path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
    </svg>
  </button>
</div>

<style>
  .banner {
    display: flex;
    align-items: flex-start;
    gap: 0.75rem;
    max-width: var(--column);
    margin: 0 auto;
    padding: 0.6rem 0.6rem 0.6rem 1rem;
    border: 1px solid var(--danger-border);
    border-radius: var(--radius);
    background: var(--danger-bg);
    color: var(--danger);
    font-size: 0.9rem;
  }

  p {
    flex: 1;
    margin: 0;
    padding-top: 0.1rem;
  }

  button {
    display: grid;
    place-items: center;
    width: 1.75rem;
    height: 1.75rem;
    border: none;
    border-radius: var(--radius-small);
    background: none;
    color: inherit;
    cursor: pointer;
  }

  button:hover {
    background: rgb(127 127 127 / 0.15);
  }
</style>
