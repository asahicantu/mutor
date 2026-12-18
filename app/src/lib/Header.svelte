<script lang="ts">
  import { open as pick } from "@tauri-apps/plugin-dialog";
  import { song, open } from "./store.svelte";

  const STEPS = ["tags", "identify", "tuning", "beats", "separate", "chords"];

  async function choose() {
    const path = await pick({
      multiple: false,
      filters: [{ name: "Audio", extensions: ["mp3", "wav", "ogg", "flac", "m4a", "aac"] }],
    });
    if (typeof path === "string") await open(path);
  }

  const a = $derived(song.analysis);
  const title = $derived.by(() => {
    if (!song.sha) return "No song open";
    const src = a?.identify?.title ? a.identify : a?.tags?.title ? a.tags : null;
    if (!src) return song.fileName;
    const year = src.year ? ` (${src.year})` : "";
    return `${src.artist ? src.artist + " – " : ""}${src.title}${year}`;
  });
  const bpm = $derived(a?.beats?.tempo_bpm);
  const cents = $derived(a?.tuning?.cents);
  const device = $derived(a?.separate?.device);

  function status(step: string) {
    const s = a?.[step];
    const p = song.progress[step];
    if (s?.error) return { kind: "error", text: s.error };
    if (s?.skipped) return { kind: "skip", text: `skipped: ${s.skipped}` };
    if (s && !s.error) return { kind: "done", text: "✓" };
    if (p) return { kind: "run", text: p.message, pct: Math.round(p.value * 100) };
    return { kind: "wait", text: "waiting" };
  }
  const banner = $derived(
    song.progress.worker?.message || song.progress.stems?.message || song.error,
  );
</script>

<header>
  <div class="row">
    <button onclick={choose}>Open song…</button>
    <strong>{title}</strong>
    {#if bpm}<span>{Math.round(bpm)} BPM</span>{/if}
    {#if cents != null}<span>{cents >= 0 ? "+" : ""}{Math.round(cents)}¢</span>{/if}
    {#if device}<span>{device}</span>{/if}
  </div>
  {#if banner}<div class="banner">{banner} <button onclick={() => (song.error = "")}>✕</button></div>{/if}
  {#if song.sha}
    <ul class="steps">
      {#each STEPS as step}
        {@const s = status(step)}
        <li class={s.kind}>
          <span class="name">{step}</span>
          {#if s.kind === "run"}
            <progress max="100" value={s.pct}></progress> {s.pct}% {s.text}
          {:else}
            {s.text}
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</header>

<style>
  header { padding: 0.6rem 1rem; border-bottom: 1px solid #333; }
  .row { display: flex; gap: 1rem; align-items: center; }
  .banner { color: #ff6b6b; margin-top: 0.4rem; }
  .steps { display: flex; flex-wrap: wrap; gap: 0.4rem 1.2rem; list-style: none; padding: 0; margin: 0.5rem 0 0; font-size: 0.8rem; }
  .name { color: #888; margin-right: 0.3rem; }
  .error { color: #ff6b6b; }
  .done { color: #6bd68a; }
  .skip, .wait { color: #999; }
  progress { width: 5rem; vertical-align: middle; }
</style>
