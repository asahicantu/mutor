<script lang="ts">
  import { onMount } from "svelte";
  import { song, send, setLoopFrames, clearLoop, setTrack, setSpeed, view } from "./store.svelte";
  import { snapTo, frameToX, xToFrame } from "./time";

  // shortcut: no zoom, the whole song always fits the width; add zoom/scroll with the editing plan.
  const RULER = 24, CHORD = 24, LANE = 64, STRIP = 170;

  let wrap: HTMLDivElement;
  let canvas = $state<HTMLCanvasElement>();
  let width = $state(600);
  let drag = $state<{ x0: number; x1: number; moved: boolean } | null>(null);
  let lastLoop: [number, number] | null = null;
  let stat: HTMLCanvasElement | null = null; // offscreen static layer

  const n = $derived(song.trackNames.length);
  const height = $derived(RULER + CHORD + n * LANE);
  const frames = $derived(view.tracks?.frames ?? 0);
  const rate = $derived(view.tracks?.sampleRate || song.pos.sampleRate || 1);
  const downs = $derived<number[]>(song.analysis?.beats?.downbeats ?? []);
  const beats = $derived<number[]>(song.analysis?.beats?.beats ?? []);
  const chords = $derived(song.analysis?.chords);

  // One gain command per animation frame per track; the display updates at once.
  const pendingGain = new Map<number, number>();
  let gainRaf = 0;
  function dropPendingGain() {
    cancelAnimationFrame(gainRaf);
    pendingGain.clear();
  }
  function gain(i: number, v: number) {
    if (song.session) {
      for (let k = song.session.gains.length; k <= i; k++) song.session.gains.push(1);
      song.session.gains[i] = v;
    }
    if (!pendingGain.size) gainRaf = requestAnimationFrame(() => {
      pendingGain.forEach((val, tr) => setTrack(tr, "gain", val));
      pendingGain.clear();
    });
    pendingGain.set(i, v);
  }

  const xOfSec = (t: number) => frameToX(t * rate, frames, width);

  function drawStatic() {
    const dpr = window.devicePixelRatio || 1;
    stat = document.createElement("canvas");
    stat.width = Math.round(width * dpr);
    stat.height = Math.round(height * dpr);
    const g = stat.getContext("2d")!;
    g.scale(dpr, dpr);
    g.font = "11px system-ui, sans-serif";
    g.textBaseline = "middle";
    g.fillStyle = "#202226";
    g.fillRect(0, 0, width, height);
    // ruler: beat ticks, bar numbers at downbeats
    g.strokeStyle = "#555";
    g.beginPath();
    for (const b of beats) {
      const x = Math.round(xOfSec(b)) + 0.5;
      g.moveTo(x, RULER - 5);
      g.lineTo(x, RULER);
    }
    g.stroke();
    g.fillStyle = "#aaa";
    let lastLabel = -100;
    downs.forEach((d, i) => {
      const x = xOfSec(d);
      g.fillRect(Math.round(x), 4, 1, RULER - 4);
      if (x - lastLabel > 28) {
        g.fillText(String(i + 1), x + 3, 9);
        lastLabel = x;
      }
    });
    // chord lane
    g.fillStyle = "#26282d";
    g.fillRect(0, RULER, width, CHORD);
    if (chords?.chords) {
      for (const c of chords.chords as { start: number; end: number; label: string }[]) {
        const x0 = xOfSec(c.start), x1 = xOfSec(c.end);
        g.fillStyle = c.label === "N" ? "#26282d" : "#34425a";
        g.fillRect(x0, RULER + 2, Math.max(x1 - x0 - 1, 1), CHORD - 4);
        if (c.label !== "N" && x1 - x0 > 18) {
          g.fillStyle = "#e6e6e6";
          g.fillText(c.label, x0 + 3, RULER + CHORD / 2);
        }
      }
    } else {
      g.fillStyle = "#888";
      const msg = !chords ? "analyzing…" : chords.error ? String(chords.error) : chords.skipped ? String(chords.skipped) : "";
      g.fillText(msg, 6, RULER + CHORD / 2);
    }
    // lanes: waveform from peaks (4000 buckets across all frames)
    song.trackNames.forEach((_, i) => {
      const y = RULER + CHORD + i * LANE;
      g.fillStyle = i % 2 ? "#1e2024" : "#222428";
      g.fillRect(0, y, width, LANE);
      const peaks = view.tracks?.peaks[i];
      if (!peaks?.length) return;
      g.fillStyle = "#5b9bd5";
      const mid = y + LANE / 2, amp = LANE / 2 - 3;
      for (let x = 0; x < width; x++) {
        const i0 = Math.floor((x / width) * peaks.length);
        const i1 = Math.max(Math.ceil(((x + 1) / width) * peaks.length), i0 + 1);
        let p = 0;
        for (let k = i0; k < i1; k++) p = Math.max(p, peaks[k] ?? 0);
        const h = Math.max(Math.min(p, 1) * amp, 0.5);
        g.fillRect(x, mid - h, 1, h * 2);
      }
    });
  }

  function paint() {
    const g = canvas?.getContext("2d");
    if (!g || !stat) return;
    const dpr = window.devicePixelRatio || 1;
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.drawImage(stat, 0, 0);
    g.scale(dpr, dpr);
    const region = drag?.moved
      ? [Math.min(drag.x0, drag.x1), Math.max(drag.x0, drag.x1)]
      : song.loopS
        ? [xOfSec(song.loopS[0]), xOfSec(song.loopS[1])]
        : null;
    if (region) {
      g.fillStyle = "rgba(255, 190, 60, 0.22)";
      g.fillRect(region[0], 0, region[1] - region[0], height);
    }
    const px = frameToX(song.pos.frame, frames, width);
    g.fillStyle = "#ff5555";
    g.fillRect(Math.round(px), 0, 1, height);
  }

  // Rebuild the static layer only when its inputs change.
  $effect(() => {
    void [width, height, frames, downs, beats, chords, view.tracks, song.trackNames];
    drawStatic();
  });

  // a new song or a track reload invalidates track indexes; the loop is per song
  $effect(() => {
    void song.trackNames;
    dropPendingGain();
  });
  $effect(() => {
    void song.sha;
    lastLoop = null;
  });

  onMount(() => {
    const ro = new ResizeObserver(() => (width = Math.max(wrap.clientWidth - STRIP, 100)));
    ro.observe(wrap);
    let raf = requestAnimationFrame(function tick() {
      paint();
      raf = requestAnimationFrame(tick);
    });
    return () => {
      ro.disconnect();
      cancelAnimationFrame(raf);
      dropPendingGain();
    };
  });

  const localX = (e: MouseEvent) => e.clientX - canvas!.getBoundingClientRect().left;

  function down(e: MouseEvent) {
    if (!frames || e.button !== 0) return;
    e.preventDefault();
    const x = localX(e);
    drag = { x0: x, x1: x, moved: false };
    const move = (m: MouseEvent) => {
      if (!drag) return;
      drag.x1 = localX(m);
      drag.moved = Math.abs(drag.x1 - drag.x0) >= 4;
    };
    const up = (u: MouseEvent) => {
      window.removeEventListener("mousemove", move);
      window.removeEventListener("mouseup", up);
      if (!drag) return;
      const x0 = drag.x0;
      const x1 = localX(u);
      const moved = Math.abs(x1 - x0) >= 4;
      drag = null;
      if (!moved) return send({ type: "seek", frame: xToFrame(x1, frames, width) });
      let a = xToFrame(Math.min(x0, x1), frames, width);
      let b = xToFrame(Math.max(x0, x1), frames, width);
      if (!u.altKey && downs.length) {
        const snap = (f: number) => Math.round(snapTo(f / rate, downs) * rate);
        a = snap(a);
        b = snap(b);
      }
      if (b > a) setLoopFrames(a, b);
    };
    window.addEventListener("mousemove", move);
    window.addEventListener("mouseup", up);
  }

  function key(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    if (t.closest("input, textarea, select") || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.repeat && (e.key === " " || e.key === "l" || e.key === "L")) return e.preventDefault();
    if (e.key === " ") {
      send({ type: song.pos.state === "playing" ? "pause" : "play" });
    } else if (e.key === "l" || e.key === "L") {
      if (song.loopS) {
        lastLoop = song.loopS;
        clearLoop();
      } else if (lastLoop) {
        setLoopFrames(Math.round(lastLoop[0] * rate), Math.round(lastLoop[1] * rate));
      }
    } else if (e.key === "[") setSpeed(song.speed - 0.05);
    else if (e.key === "]") setSpeed(song.speed + 0.05);
    else if (e.key === "Home") send({ type: "seek", frame: 0 });
    else return;
    e.preventDefault();
  }
</script>

<svelte:window onkeydown={key} />

<div class="tl" bind:this={wrap}>
  {#if n}
    <div class="strips" style="width:{STRIP}px; padding-top:{RULER + CHORD}px">
      {#each song.trackNames as name, i (name)}
        <div class="strip" style="height:{LANE}px">
          <span class="name">{name}</span>
          <span class="ms">
            <button class:on={song.session?.muted[i]} onclick={() => setTrack(i, "mute", !song.session?.muted[i])}>M</button>
            <button class:on={song.session?.soloed[i]} onclick={() => setTrack(i, "solo", !song.session?.soloed[i])}>S</button>
          </span>
          <input
            type="range" min="0" max="2" step="0.05" value={song.session?.gains[i] ?? 1}
            oninput={(e) => gain(i, +e.currentTarget.value)} />
        </div>
      {/each}
    </div>
    <canvas
      bind:this={canvas}
      onmousedown={down}
      width={Math.round(width * (window.devicePixelRatio || 1))}
      height={Math.round(height * (window.devicePixelRatio || 1))}
      style="width:{width}px; height:{height}px"></canvas>
  {:else}
    <p>Open a song to start.</p>
  {/if}
</div>

<style>
  .tl { display: flex; position: relative; }
  .strips { flex: none; box-sizing: border-box; }
  .strip { box-sizing: border-box; padding: 4px 8px; display: grid; grid-template-columns: 1fr auto; align-items: center; border-bottom: 1px solid #2c2e33; }
  .name { text-transform: capitalize; }
  .ms button { padding: 0.1rem 0.4rem; margin-left: 2px; }
  .ms .on { background: #3a6ea5; }
  .strip input { grid-column: 1 / 3; width: 100%; }
  canvas { cursor: crosshair; display: block; }
</style>
