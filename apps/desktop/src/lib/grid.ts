import type { Anchor, Section } from './types';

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

/** Endroit du morceau : `phrase.mesure.temps`, comme « 6.68.2 », et la phrase en cours. */
export function placeAt(a: Anchor[], sections: Section[], sec: number): { text: string; section: Section | null } | null {
  const at = beatAt(a, sec);
  if (at === null) return null;
  // Un arrondi ne doit pas laisser affiché le temps d'avant quand la lecture est posée sur un temps.
  const beat = Math.floor(at + 0.002);
  const bar = `${Math.floor(beat / 4) + 1}.${(((beat % 4) + 4) % 4) + 1}`;
  const i = sections.findIndex((s) => sec >= s.start - 0.01 && sec < s.end - 0.01);
  return { text: i < 0 ? bar : `${i + 1}.${bar}`, section: sections[i] ?? null };
}
