// Shared song state (runes module). Task 8 reads `song` and calls the helpers.
import * as api from "./api";
import type { Analysis, Position, Progress, SongView, TracksInfo } from "./api";

export const song = $state({
  sha: null as string | null,
  fileName: "",
  analysis: null as Analysis,
  trackNames: [] as string[],
  tracks: null as TracksInfo | null,
  session: null as SongView["session"] | null,
  progress: {} as Record<string, Progress>, // by step
  pos: { frame: 0, state: "stopped", sampleRate: 48000, error: null } as Position,
  speed: 1,
  reverse: false,
  loopS: null as [number, number] | null,
  error: "",
});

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
      song.tracks = v.tracks;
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

export function send(cmd: api.TransportCmd) {
  api.transport(cmd).then(() => (song.error = ""), (e) => (song.error = String(e)));
}

export function setLoopFrames(start: number, end: number) {
  const r = song.tracks?.sampleRate || song.pos.sampleRate;
  song.loopS = [start / r, end / r];
  send({ type: "loop", startFrame: start, endFrame: end });
}

export function clearLoop() {
  song.loopS = null;
  send({ type: "clearLoop" });
}

/** Subscribes to backend events; returns the unsubscribe function. */
export async function listenAll() {
  const un = await Promise.all([
    api.onPosition((p) => (song.pos = p)),
    api.onAnalysisProgress((p) => {
      if (p.sha === song.sha) song.progress[p.step] = p;
    }),
    api.onAnalysisUpdated((p) => {
      if (p.sha === song.sha) song.analysis = p.analysis;
    }),
    api.onTracksChanged((p) => {
      if (p.sha !== song.sha) return;
      song.trackNames = p.trackNames;
      song.tracks = p.tracks;
    }),
  ]);
  return () => un.forEach((f) => f());
}
