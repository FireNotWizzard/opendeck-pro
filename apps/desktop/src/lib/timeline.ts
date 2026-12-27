// Calculs du montage : durée, aimantation, coupe. Fonctions pures, testées à part.
import { beatAt } from './grid';
import type { Anchor, Automation, Clip, Point, Project } from './types';

export const clipLen = (c: Clip) => (c.sourceOut - c.sourceIn) / c.rate;
export const clipEnd = (c: Clip) => c.start + clipLen(c);
export const projectLen = (p: Project) => p.clips.reduce((m, c) => Math.max(m, clipEnd(c)), 0);
/** Instant du morceau joué à l'instant `t` du montage. */
export const sourceAt = (c: Clip, t: number) => c.sourceIn + (t - c.start) * c.rate;

export type ParamId = 'volume' | 'low' | 'mid' | 'high' | 'filter' | 'fxWet' | 'stem0' | 'stem1' | 'stem2' | 'stem3' | 'stem4';
export const PARAMS: Record<ParamId, { min: number; max: number; base: number }> = {
  volume: { min: 0, max: 1.5, base: 1 },
  low: { min: 0, max: 2, base: 1 },
  mid: { min: 0, max: 2, base: 1 },
  high: { min: 0, max: 2, base: 1 },
  filter: { min: -1, max: 1, base: 0 },
  fxWet: { min: 0, max: 1, base: 0 },
  stem0: { min: 0, max: 1.5, base: 1 },
  stem1: { min: 0, max: 1.5, base: 1 },
  stem2: { min: 0, max: 1.5, base: 1 },
  stem3: { min: 0, max: 1.5, base: 1 },
  stem4: { min: 0, max: 1.5, base: 1 },
};

export function getCurve(a: Automation, p: ParamId): Point[] {
  return p.startsWith('stem') ? (a.stems[Number(p[4])] ?? []) : a[p as 'volume'];
}
export function setCurve(a: Automation, p: ParamId, v: Point[]): Automation {
  const s = [...v].sort((x, y) => x.t - y.t);
  if (!p.startsWith('stem')) return { ...a, [p]: s };
  const i = Number(p[4]);
  return { ...a, stems: Array.from({ length: 5 }, (_, k) => (k === i ? s : (a.stems[k] ?? []))) };
}
export const emptyAutomation = (): Automation => ({ volume: [], low: [], mid: [], high: [], filter: [], fxWet: [], stems: [[], [], [], [], []] });

export function valueAt(c: Point[], t: number, base: number): number {
  const i = c.findIndex((p) => p.t > t);
  if (!c.length) return base;
  if (i === 0) return c[0]?.v ?? base;
  if (i < 0) return c.at(-1)?.v ?? base;
  const [a, b] = [c[i - 1], c[i]];
  if (!a || !b) return base;
  return a.v + ((b.v - a.v) * (t - a.t)) / Math.max(1e-9, b.t - a.t);
}

/** Décale `start` pour que les temps du clip tombent sur ceux de `other`, au multiple de `every` temps le plus proche. */
export function snapTo(c: Clip, ca: Anchor[], other: Clip, oa: Anchor[], start: number, every: number): number {
  const t0 = Math.max(start, other.start);
  const mine = beatAt(ca, c.sourceIn + (t0 - start) * c.rate);
  const theirs = beatAt(oa, sourceAt(other, t0));
  if (mine === null || theirs === null || other.bpm <= 0) return start;
  let d = (mine - theirs) % every;
  if (d > every / 2) d -= every;
  if (d < -every / 2) d += every;
  return Math.max(0, start + (d * 60) / (other.bpm * other.rate));
}

/** Coupe un clip en deux à l'instant `t` du montage ; l'automation est partagée sans saut de valeur. */
export function split(c: Clip, t: number, id: string): [Clip, Clip] | null {
  const cut = t - c.start;
  if (cut < 0.05 || cut > clipLen(c) - 0.05) return null;
  const src = sourceAt(c, t);
  const part = (left: boolean): Automation => {
    let a = c.automation;
    for (const p of Object.keys(PARAMS) as ParamId[]) {
      const cur = getCurve(c.automation, p);
      if (!cur.length) continue;
      const v = valueAt(cur, cut, PARAMS[p].base);
      a = setCurve(a, p, left ? [...cur.filter((x) => x.t < cut), { t: cut, v }] : [{ t: 0, v }, ...cur.filter((x) => x.t > cut).map((x) => ({ t: x.t - cut, v: x.v }))]);
    }
    return a;
  };
  return [{ ...c, sourceOut: src, automation: part(true) }, { ...c, id, start: t, sourceIn: src, automation: part(false) }];
}

/** Rogne le début sans déplacer le reste : l'automation suit le son. */
export function trimStart(c: Clip, t: number): Clip {
  const at = Math.min(Math.max(0, t, c.start - c.sourceIn / c.rate), clipEnd(c) - 0.2);
  const d = at - c.start;
  let a = c.automation;
  for (const p of Object.keys(PARAMS) as ParamId[]) {
    const cur = getCurve(c.automation, p);
    if (!cur.length) continue;
    const kept = cur.map((x) => ({ t: x.t - d, v: x.v })).filter((x) => x.t >= 0);
    a = setCurve(a, p, d > 0 ? [{ t: 0, v: valueAt(cur, d, PARAMS[p].base) }, ...kept.filter((x) => x.t > 0)] : kept);
  }
  return { ...c, start: at, sourceIn: Math.max(0, c.sourceIn + d * c.rate), automation: a };
}
