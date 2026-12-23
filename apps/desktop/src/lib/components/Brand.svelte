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
</style>
