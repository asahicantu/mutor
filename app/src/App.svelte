<script lang="ts">
  import { onMount } from "svelte";
  import Header from "./lib/Header.svelte";
  import Transport from "./lib/Transport.svelte";
  import Timeline from "./lib/Timeline.svelte";
  import { listenAll } from "./lib/store.svelte";

  onMount(() => {
    const un = listenAll();
    return () => void un.then((f) => f());
  });
</script>

<Header />
<Transport />
<main>
  <Timeline />
</main>

<style>
  :global(body) { margin: 0; background: #1a1b1e; color: #ddd; font: 14px system-ui, sans-serif; }
  :global(button) { background: #2c2e33; color: inherit; border: 1px solid #444; border-radius: 4px; padding: 0.3rem 0.7rem; cursor: pointer; }
  :global(button:hover) { background: #383b41; }
  main { padding: 1rem; }
</style>
