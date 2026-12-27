import type { Anchor } from './types';

/** Ancre active à l'instant `sec` ; la première vaut aussi pour ce qui la précède. */
function anchorAt(a: Anchor[], sec: number): Anchor | undefined {
  let r = a[0];
  for (const x of a) {
    if (x.pos > sec) break;
    r = x;
  }
  return r;
}

export function beatAt(a: Anchor[], sec: number): number | null {
  const r = anchorAt(a, sec);
  return r ? r.beat + ((sec - r.pos) * r.bpm) / 60 : null;
}

export function timeAt(a: Anchor[], beat: number): number | null {
  let r = a[0];
  for (const x of a) {
    if (x.beat > beat) break;
    r = x;
  }
  return r ? r.pos + ((beat - r.beat) * 60) / r.bpm : null;
}

export const bpmAt = (a: Anchor[], sec: number) => anchorAt(a, sec)?.bpm ?? null;

/** Appelle `f(seconde, numéro du temps)` pour chaque temps visible, au plus `max` fois. */
export function eachBeat(a: Anchor[], from: number, to: number, every: number, f: (sec: number, beat: number) => void, max = 600): void {
  const start = beatAt(a, from);
  if (start === null) return;
  let b = Math.ceil(start / every) * every;
  for (let i = 0; i < max; i++, b += every) {
    const s = timeAt(a, b);
    if (s === null || s > to) return;
    f(s, b);
  }
}
