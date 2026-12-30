import type { CSSProperties } from 'react';
import { usePrefs } from './prefs';
import { paintFor, spectrum, type Paint } from './waveform';

/** Police des dessins sur canevas, identique à celle des textes. */
export const CANVAS_FONT = '"Geist Variable", system-ui, sans-serif';
/** Mêmes teintes que `CUE_COLORS` côté Rust, pour les repères sans couleur enregistrée. */
export const CUE_COLORS = ['#ff5a6e', '#ff9d45', '#ffd34d', '#4cd98a', '#38cbe6', '#5b8dff', '#a97cff', '#f07bdc'];
export const cueColor = (c: string | undefined, i: number) => c || CUE_COLORS[i % 8] || '#ff5a6e';
export const STEM_COLORS = ['#f07bdc', '#ff9d45', '#4cd98a', '#5b8dff', '#aeb4be'];
export const SECTION_COLORS = { intro: '#5b6b8c', verse: '#4a7f86', build: '#c08a3a', drop: '#e0566a', break: '#7f6bb8', outro: '#59606b' } as const;

/** Couleurs du deck, prêtes pour le CSS : `--deck` pour les aplats, `--ink` lisible en texte dans les deux modes. */
export function useDeckStyle(d: number): CSSProperties {
  const c = usePrefs((s) => s.colors[d as 0] ?? s.colors[0]);
  return { '--deck': c } as CSSProperties;
}
const paints = new Map<string, Paint>();
/** Couleurs de la forme d'onde d'un deck : par fréquence, ou nuances de la couleur du deck. */
export function useDeckPaint(d: number): Paint {
  const rgb = usePrefs((s) => s.waveColor === 'rgb');
  const c = usePrefs((s) => s.colors[d as 0] ?? s.colors[0]);
  const day = usePrefs((s) => s.day);
  if (rgb) return spectrum(day);
  const k = `${c}${day}`;
  const hit = paints.get(k) ?? paintFor(c, day);
  paints.set(k, hit);
  return hit;
}
