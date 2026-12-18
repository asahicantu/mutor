/** Bar.beat readout. Downbeats are a subset of beats, so a downbeat reads `.1`. */
export function barBeat(t: number, beats: number[], downbeats: number[]): string {
  if (!beats.length) return "—";
  const bar = downbeats.filter((d) => d <= t).length;
  if (!bar) return `0.${beats.filter((b) => b <= t).length + 1}`; // pickup before the first downbeat
  const last = downbeats[bar - 1];
  return `${bar}.${beats.filter((b) => b <= t && b > last).length + 1}`;
}
