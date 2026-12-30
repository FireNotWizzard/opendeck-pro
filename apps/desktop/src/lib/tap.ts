// Tempo tapé : la pente des appuis, plus stable qu'un simple écart entre les deux derniers.

export interface Taps {
  at: number[];
}
export const newTaps = (): Taps => ({ at: [] });

/** Ajoute un appui (en millisecondes) et rend le tempo, ou `null` avant le quatrième. */
export function tap(t: Taps, ms: number): number | null {
  const last = t.at.at(-1);
  // Deux secondes sans appui : on recommence un comptage.
  if (last !== undefined && ms - last > 2_000) t.at = [];
  t.at.push(ms);
  if (t.at.length > 32) t.at.shift();
  const n = t.at.length;
  if (n < 4) return null;
  const [mx, my] = [(n - 1) / 2, t.at.reduce((s, v) => s + v, 0) / n];
  let [up, down] = [0, 0];
  t.at.forEach((v, i) => {
    up += (i - mx) * (v - my);
    down += (i - mx) ** 2;
  });
  const bpm = 60_000 / (up / down);
  return bpm >= 30 && bpm <= 300 ? Math.round(bpm * 10) / 10 : null;
}
