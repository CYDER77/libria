<!--
  The app's logo. It says nothing to a screen reader: the app's name is
  always written nearby.
-->
<script lang="ts">
  // The app's own icon, so that both always match. Kept as a file: Vite
  // writes small images inside the page, which the window's CSP refuses.
  import logo from '../../../src-tauri/icons/128x128.png?no-inline'

  interface Props {
    /** The side of the square it takes, in CSS pixels; 64 at most to stay sharp. */
    size: number
  }

  let { size }: Props = $props()
</script>

<img src={logo} width={size} height={size} alt="" draggable="false" />

<style>
  img {
    display: block;
    flex: none;
  }
</style>
