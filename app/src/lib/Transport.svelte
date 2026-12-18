<script lang="ts">
  import { song, send, clearLoop } from "./store.svelte";
  import { barBeat } from "./time";

  const playing = $derived(song.pos.state === "playing");
  const t = $derived(song.pos.frame / (song.pos.sampleRate || 1));
  const a = $derived(song.analysis);

  const bb = $derived(barBeat(t, a?.beats?.beats ?? [], a?.beats?.downbeats ?? []));
  const clock = $derived(
    `${String(Math.floor(t / 60)).padStart(2, "0")}:${(t % 60).toFixed(1).padStart(4, "0")}`,
  );
  const fmt = (s: number) => s.toFixed(1) + "s";
</script>

<div class="bar">
  <button onclick={() => send({ type: playing ? "pause" : "play" })}>{playing ? "❚❚" : "▶"}</button>
  <button onclick={() => send({ type: "stop" })}>■</button>
  <button onclick={() => send({ type: "seek", frame: 0 })}>◀◀</button>
  <button
    class:on={song.reverse}
    onclick={() => {
      song.reverse = !song.reverse;
      send({ type: "direction", reverse: song.reverse });
    }}>⇆</button>
  <label>
    <input
      type="range" min="0.25" max="1.5" step="0.05" value={song.speed}
      oninput={(e) => (song.speed = +e.currentTarget.value)}
      onchange={() => send({ type: "speed", value: song.speed })} />
    {song.speed.toFixed(2).replace(/0$/, "")}×
  </label>
  <span class="pos">{bb} · {clock}</span>
  {#if song.loopS}
    <span>loop {fmt(song.loopS[0])} → {fmt(song.loopS[1])}
      <button onclick={clearLoop}>✕</button></span>
  {/if}
  {#if song.pos.error}<span class="err">{song.pos.error}</span>{/if}
</div>

<style>
  .bar { display: flex; gap: 0.6rem; align-items: center; padding: 0.5rem 1rem; border-bottom: 1px solid #333; }
  .on { background: #3a6ea5; }
  .pos { font-variant-numeric: tabular-nums; }
  .err { color: #ff6b6b; }
</style>
