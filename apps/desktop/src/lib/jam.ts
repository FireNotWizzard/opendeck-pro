// Notes du synthé Jam : toujours dans la gamme choisie, donc jamais fausses.
import { parse, shift, tonic } from './camelot';
import { tr } from './i18n';

export const NOTE_NAMES = ['C', 'C#', 'D', 'Eb', 'E', 'F', 'F#', 'G', 'Ab', 'A', 'Bb', 'B'];
export const SCALES: Record<string, number[]> = {
  minor: [0, 2, 3, 5, 7, 8, 10],
  major: [0, 2, 4, 5, 7, 9, 11],
  pentaMinor: [0, 3, 5, 7, 10],
  pentaMajor: [0, 2, 4, 7, 9],
  blues: [0, 3, 5, 6, 7, 10],
  dorian: [0, 2, 3, 5, 7, 9, 10],
  harmonic: [0, 2, 3, 5, 7, 8, 11],
};
export const scaleName = (id: string) =>
  ({
    minor: tr('Mineur', 'Minor'), major: tr('Majeur', 'Major'), pentaMinor: tr('Pentatonique mineur', 'Minor pentatonic'), pentaMajor: tr('Pentatonique majeur', 'Major pentatonic'),
    blues: 'Blues', dorian: tr('Dorien', 'Dorian'), harmonic: tr('Mineur harmonique', 'Harmonic minor'),
  })[id] ?? id;

/** Gamme à jouer sur un morceau : la sienne, transposition du deck comprise. */
export function scaleOf(camelot: string | null | undefined, semis: number): { root: number; scale: string } | null {
  const c = parse(camelot);
  if (!c) return null;
  const k = shift(c, Math.round(semis));
  return { root: tonic(k), scale: k.minor ? 'minor' : 'major' };
}

/** Note MIDI du degré `i` de la gamme, compté depuis la tonique de l'octave `octave`. */
export function degree(root: number, scale: string, octave: number, i: number): number {
  const s = SCALES[scale] ?? [0];
  return Math.min(127, (octave + 1) * 12 + root + Math.floor(i / s.length) * 12 + (s[i % s.length] ?? 0));
}

/** Notes d'une touche : une seule, ou l'accord de trois sons bâti sur ce degré. */
export const notesOf = (root: number, scale: string, octave: number, i: number, chord: boolean): number[] =>
  (chord ? [0, 2, 4] : [0]).map((k) => degree(root, scale, octave, i + k));
export const noteName = (n: number) => `${NOTE_NAMES[n % 12] ?? ''}${Math.floor(n / 12) - 1}`;
