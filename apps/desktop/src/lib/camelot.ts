// Roue Camelot : mêmes règles que `Key::compatibility` côté Rust.
export interface Cam {
  n: number;
  minor: boolean;
}

export function parse(s: string | null | undefined): Cam | null {
  const m = /^(1[0-2]|[1-9])([AB])$/.exec(s ?? '');
  return m ? { n: Number(m[1]), minor: m[2] === 'A' } : null;
}
export const name = (c: Cam) => `${c.n}${c.minor ? 'A' : 'B'}`;

const MAJOR = ['B', 'F#', 'Db', 'Ab', 'Eb', 'Bb', 'F', 'C', 'G', 'D', 'A', 'E'];
const MINOR = ['Abm', 'Ebm', 'Bbm', 'Fm', 'Cm', 'Gm', 'Dm', 'Am', 'Em', 'Bm', 'F#m', 'Dbm'];
export const musical = (c: Cam) => (c.minor ? MINOR : MAJOR)[c.n - 1] ?? '';

/** Tonalité après transposition de `semi` demi-tons : +1 demi-ton = +7 crans. */
export function shift(c: Cam, semi: number): Cam {
  return { n: ((((c.n - 1 + semi * 7) % 12) + 12) % 12) + 1, minor: c.minor };
}

export type Relation = 'same' | 'relative' | 'next' | 'boost' | 'none';
export function relation(a: Cam, b: Cam): Relation {
  const up = (b.n - a.n + 12) % 12;
  const same = a.minor === b.minor;
  if (up === 0) return same ? 'same' : 'relative';
  if (same && (up === 1 || up === 11)) return 'next';
  if (same && up === 7) return 'boost';
  return 'none';
}

/** Teinte de la tonalité : le tour de roue fait le tour du cercle chromatique. */
export const hue = (c: Cam) => ((c.n - 1) * 30 + 170) % 360;
export const keyColor = (c: Cam | null, day = false) =>
  c ? `oklch(${day ? 0.5 : c.minor ? 0.72 : 0.82} ${c.minor ? 0.13 : 0.15} ${hue(c)})` : 'var(--dim)';

/** Plus petite transposition, en demi-tons, qui rend `mine` compatible avec `ref` ; 0 si elle l'est déjà. */
export function matchShift(mine: Cam, ref: Cam): number {
  const good = (s: number, r: Relation[]) => r.includes(relation(ref, shift(mine, s)));
  for (const s of [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6]) if (good(s, s ? ['same', 'relative', 'next'] : ['same', 'relative', 'next', 'boost'])) return s;
  return 0;
}

/** Tonique en classe de hauteur : 0 = do, 9 = la. */
export const tonic = (c: Cam) => ((((c.minor ? 9 : 0) + (c.n - 8) * 7) % 12) + 12) % 12;
