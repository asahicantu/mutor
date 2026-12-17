<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  let reply = $state("…");
  invoke<string>("ping").then((r) => (reply = r));
</script>

<main>
  <h1>mutor</h1>
  <p>ping: {reply}</p>
</main>
