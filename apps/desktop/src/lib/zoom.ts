// Zoom des formes d'onde : des mesures visibles, les mêmes pour tous les decks.
import { engineState } from './engine';
import { clamp } from './format';
import { prefs, setPrefs } from './prefs';

export const ZOOMS = [2, 3, 4, 6, 8, 12, 16, 24, 32] as const;

/** Cran voisin de `bars` ; `dir` positif montre moins de mesures. */
export function stepZoom(bars: number, dir: number): number {
  let at = 0;
  ZOOMS.forEach((z, i) => {
    if (Math.abs(z - bars) < Math.abs((ZOOMS[at] ?? 0) - bars)) at = i;
  });
  return ZOOMS[clamp(at - Math.sign(dir), 0, ZOOMS.length - 1)] ?? 8;
}
export const zoomBy = (dir: number) => setPrefs({ bars: stepZoom(prefs().bars, dir) });

let turned = 0;
let turnedAt = 0;
/** Un cran de molette, ou l'équivalent sur un pavé tactile, change le zoom d'un cran. */
export function wheelZoom(e: { deltaY: number; deltaMode: number; timeStamp: number }): void {
  if (e.timeStamp - turnedAt > 250 || turned * e.deltaY < 0) turned = 0;
  turnedAt = e.timeStamp;
  turned += e.deltaMode ? e.deltaY * 33 : e.deltaY;
  if (Math.abs(turned) < 60) return;
  zoomBy(-turned);
  turned = 0;
}

/** Durée visible, en temps réel : quatre temps par mesure au tempo de l'horloge maître. */
export const spanOf = (bars: number, bpm: number) => (bars * 240) / (bpm >= 20 ? bpm : 120);

let span = 0;
let drawnAt = -1;
/** Durée visible à cette image, commune à tous les bandeaux : deux decks calés restent alignés pendant le zoom. */
export function visibleSecs(now: number): number {
  if (now === drawnAt) return span;
  const goal = spanOf(clamp(prefs().bars, 2, 32), engineState().clockBpm);
  span = !span || Math.abs(goal - span) < goal * 0.002 ? goal : span + (goal - span) * 0.22;
  drawnAt = now;
  return span;
}
export const shownSecs = () => span || spanOf(prefs().bars, 120);
