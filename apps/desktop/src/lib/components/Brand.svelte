<!-- The app's logo and name, at the start of the bar at the top. -->
<script lang="ts">
  import { i18n } from '../i18n'
  import Logo from './Logo.svelte'
</script>

<div class="brand">
  <Logo size={24} />
  <span>{i18n.m.app.name}</span>
</div>

<style>
  .brand {
    display: flex;
    flex: none;
    align-items: center;
    gap: 0.5rem;
    font-weight: 650;
    letter-spacing: 0.01em;
  }

  /* The logo says it alone where the bar has no room, except to screen readers. */
  @media (max-width: 35rem) {
    .brand {
      position: relative;
    }

    span {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
  }
</style>
