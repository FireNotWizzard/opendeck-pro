import type { CSSProperties } from 'react';
import { usePrefs } from './prefs';
import { paintFor, type Paint } from './waveform';

export const CUE_COLORS = ['#ff4d4d', '#ff9d2e', '#f5d90a', '#5fe36b', '#22d3c5', '#4aa8ff', '#a78bfa', '#ff6ac1'];
export const cueColor = (c: string | undefined, i: number) => c || CUE_COLORS[i % 8] || '#ff4d4d';
export const STEM_COLORS = ['#ff6ac1', '#ff9d2e', '#5fe36b', '#4aa8ff', '#b7bdc6'];
export const SECTION_COLORS = { intro: '#6b8cff', verse: '#3fb8af', build: '#ffb224', drop: '#ff4d4d', break: '#a78bfa', outro: '#7a828c' } as const;

/** Couleurs du deck, prêtes pour le CSS : `--deck` pour les aplats, `--ink` lisible en texte dans les deux modes. */
export function useDeckStyle(d: number): CSSProperties {
  const c = usePrefs((s) => s.colors[d as 0] ?? s.colors[0]);
  return { '--deck': c } as CSSProperties;
}
const paints = new Map<string, Paint>();
export function useDeckPaint(d: number): Paint {
  const c = usePrefs((s) => s.colors[d as 0] ?? s.colors[0]);
  const day = usePrefs((s) => s.day);
  const k = `${c}${day}`;
  const hit = paints.get(k) ?? paintFor(c, day);
  paints.set(k, hit);
  return hit;
}
