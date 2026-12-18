// Shared song state (runes module). Task 8 reads `song` and calls the helpers.
import * as api from "./api";
import type { Analysis, Position, Progress, SongView, TracksInfo } from "./api";

export const song = $state({
  sha: null as string | null,
  fileName: "",
  analysis: null as Analysis,
  trackNames: [] as string[],
  session: null as SongView["session"] | null,
  progress: {} as Record<string, Progress>, // by step
  pos: { frame: 0, state: "stopped", sampleRate: 48000, error: null } as Position,
  speed: 1,
  reverse: false,
  loopS: null as [number, number] | null,
  error: "",
});

/** Peaks hold ~28k numbers: a raw field is not deep-proxied; reassign it to notify. */
class View {
  tracks = $state.raw<TracksInfo | null>(null);
}
export const view = new View();

export async function open(path: string) {
  song.error = "";
  try {
    const v = await api.openSong(path);
    const same = v.sha === song.sha;
    song.sha = v.sha;
    song.fileName = path.split(/[\\/]/).pop() ?? path;
    song.analysis = v.analysis;
    song.session = v.session;
    // re-opening the current song: keep newer stems and progress
    if (!same || v.trackNames.length >= song.trackNames.length) {
      song.trackNames = v.trackNames;
      view.tracks = v.tracks;
    }
    if (!same) song.progress = {};
    song.speed = v.session.speed;
    song.loopS = v.session.loopS;
    song.reverse = false; // backend resets direction on open
    await api.startAnalysis();
  } catch (e) {
    song.error = String(e);
  }
}

// transport is an async command (tokio pool), so chain invokes to keep them in order
let queue: Promise<unknown> = Promise.resolve();
export function send(cmd: api.TransportCmd) {
  queue = queue.then(() =>
    api.transport(cmd).then(() => (song.error = ""), (e) => (song.error = String(e))),
  );
}

export function setLoopFrames(start: number, end: number) {
  const r = view.tracks?.sampleRate || song.pos.sampleRate;
  song.loopS = [start / r, end / r];
  send({ type: "loop", startFrame: start, endFrame: end });
  // the transport wraps only inside the region, so bring a playhead outside it in
  const f = song.pos.frame;
  if (f < start || f >= end) send({ type: "seek", frame: start });
}

export function clearLoop() {
  song.loopS = null;
  send({ type: "clearLoop" });
}

/** Sends a per-track change and mirrors it into the session so the controls follow. */
export function setTrack(track: number, key: "mute" | "solo" | "gain", v: boolean | number) {
  const s = song.session;
  if (s) {
    const a = key === "gain" ? s.gains : key === "mute" ? s.muted : s.soloed;
    for (let i = a.length; i <= track; i++) (a as (boolean | number)[]).push(key === "gain" ? 1 : false);
    (a as (boolean | number)[])[track] = v;
  }
  send(key === "gain" ? { type: "gain", track, value: v as number } : { type: key, track, on: v as boolean });
}

export function setSpeed(v: number) {
  song.speed = Math.min(1.5, Math.max(0.25, Math.round(v * 20) / 20));
  send({ type: "speed", value: song.speed });
}

/** Subscribes to backend events; returns the unsubscribe function. */
export async function listenAll() {
  const un = await Promise.all([
    api.onPosition((p) => {
      song.pos = p;
    }),
    api.onAnalysisProgress((p) => {
      if (p.sha === song.sha) song.progress[p.step] = p;
    }),
    api.onAnalysisUpdated((p) => {
      if (p.sha === song.sha) song.analysis = p.analysis;
    }),
    api.onTracksChanged((p) => {
      if (p.sha !== song.sha) return;
      song.trackNames = p.trackNames;
      view.tracks = p.tracks;
      const s = song.session; // the backend drops per-track settings when the layout changes
      if (s && s.tracks.join("\0") !== p.trackNames.join("\0")) {
        s.tracks = p.trackNames;
        s.gains = [];
        s.muted = [];
        s.soloed = [];
      }
    }),
  ]);
  return () => un.forEach((f) => f());
}
