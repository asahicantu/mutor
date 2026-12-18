/** Bar.beat readout. Downbeats are a subset of beats, so a downbeat reads `.1`. */
export function barBeat(t: number, beats: number[], downbeats: number[]): string {
  if (!beats.length) return "—";
  const bar = downbeats.filter((d) => d <= t).length;
  if (!bar) return `0.${beats.filter((b) => b <= t).length + 1}`; // pickup before the first downbeat
  const last = downbeats[bar - 1];
  return `${bar}.${beats.filter((b) => b <= t && b > last).length + 1}`;
}

/** Nearest value in `xs` to `t` (or `t` when empty). */
export function snapTo(t: number, xs: number[]): number {
  return xs.reduce((best, x) => (Math.abs(x - t) < Math.abs(best - t) ? x : best), xs[0] ?? t);
}

/** Pixel x for a frame, and back, over a lane `w` px wide spanning `frames`. */
export const frameToX = (f: number, frames: number, w: number) => (frames ? (f / frames) * w : 0);
export const xToFrame = (x: number, frames: number, w: number) =>
  Math.round(Math.min(Math.max(x / (w || 1), 0), 1) * frames);
