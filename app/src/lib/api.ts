import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type TracksInfo = { sampleRate: number; frames: number; peaks: number[][] };
export type Session = {
  schemaVersion: number;
  source: string;
  tracks: string[];
  gains: number[];
  muted: boolean[];
  soloed: boolean[];
  speed: number;
  loopS: [number, number] | null;
};
// Loose on purpose: any step may be {error} or {skipped}.
export type Step = { error?: string; skipped?: string; [k: string]: any };
export type Analysis = Record<string, Step | any> | null;
export type SongView = {
  sha: string;
  analysis: Analysis;
  trackNames: string[];
  tracks: TracksInfo;
  session: Session;
};
export type TransportCmd =
  | { type: "play" | "pause" | "stop" | "clearLoop" }
  | { type: "seek"; frame: number }
  | { type: "speed"; value: number }
  | { type: "loop"; startFrame: number; endFrame: number }
  | { type: "direction"; reverse: boolean }
  | { type: "gain"; track: number; value: number }
  | { type: "mute" | "solo"; track: number; on: boolean };
export type Position = {
  frame: number;
  state: "stopped" | "playing" | "paused";
  sampleRate: number;
  error: string | null;
};
export type Progress = { sha: string; step: string; value: number; message: string };

export const openSong = (path: string) => invoke<SongView>("open_song", { path });
export const startAnalysis = () => invoke<void>("start_analysis");
export const transport = (cmd: TransportCmd) => invoke<void>("transport", { cmd });

export const onPosition = (cb: (p: Position) => void): Promise<UnlistenFn> =>
  listen<Position>("position", (e) => cb(e.payload));
export const onAnalysisProgress = (cb: (p: Progress) => void): Promise<UnlistenFn> =>
  listen<Progress>("analysis-progress", (e) => cb(e.payload));
export const onAnalysisUpdated = (
  cb: (p: { sha: string; analysis: Analysis }) => void,
): Promise<UnlistenFn> => listen("analysis-updated", (e) => cb(e.payload as any));
export const onTracksChanged = (
  cb: (p: { sha: string; trackNames: string[]; tracks: TracksInfo }) => void,
): Promise<UnlistenFn> => listen("tracks-changed", (e) => cb(e.payload as any));
