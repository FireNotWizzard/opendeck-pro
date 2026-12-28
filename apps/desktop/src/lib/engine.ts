// État temps réel du moteur : instantanés à 50 Hz, prolongés entre deux pour un affichage fluide.
import { useSyncExternalStore } from 'react';
import { share } from './share';
import { call } from './transport';
import type { BusId, DeckCmd, DeckState, EngineCmd, EngineState, FxCmd, JamCmd, MixerCmd, PatternCmd, SamplerCmd } from './types';

let snap: EngineState | null = null;
let at = 0;
const subs = new Set<() => void>();
const heads: number[] = [0, 0, 0, 0];
let previewHead = 0;

export function pushEngine(s: EngineState): void {
  snap = snap ? share(snap, s) : s;
  at = performance.now();
  subs.forEach((f) => f());
}

export function engineState(): EngineState {
  if (!snap) throw new Error('moteur pas encore prêt');
  return snap;
}

const sub = (f: () => void) => {
  subs.add(f);
  return () => subs.delete(f);
};

export function useEngine<T>(sel: (e: EngineState) => T): T {
  return useSyncExternalStore(sub, () => sel(engineState()));
}
export const useDeck = <T>(d: number, sel: (s: DeckState) => T): T => useEngine((e) => sel(deckOf(e, d)));

export function deckOf(e: EngineState, d: number): DeckState {
  const s = e.decks[d];
  if (!s) throw new Error(`deck ${d}`);
  return s;
}

/** Tête de lecture estimée à cet instant, en secondes. */
export const headOf = (d: number) => heads[d] ?? 0;
export const previewPos = () => previewHead;

/** Rapproche doucement l'estimation de l'instantané, et saute quand l'écart vient d'un vrai déplacement. */
export function follow(head: number, target: number, step: number): number {
  const p = head + step;
  const err = target - p;
  return Math.abs(err) > 0.08 ? target : p + err * 0.12;
}

const frames = new Set<(now: number) => void>();
let raf = 0;
let last = 0;
function loop(now: number): void {
  const dt = Math.min(0.1, (now - last) / 1000);
  last = now;
  if (snap) {
    // Au-delà de 100 ms sans nouvelles, on fige plutôt que d'inventer.
    const age = Math.min(0.1, Math.max(0, (now - at) / 1000));
    snap.decks.forEach((d, i) => {
      const v = d.playing || d.scratching ? d.rate : 0;
      heads[i] = follow(heads[i] ?? 0, d.position + v * age, v * dt);
    });
    previewHead = snap.previewSec === null ? 0 : follow(previewHead, snap.previewSec + age, dt);
  }
  frames.forEach((f) => f(now));
  raf = frames.size ? requestAnimationFrame(loop) : 0;
}

/** Boucle d'affichage unique, partagée par tous les dessins. */
export function onFrame(f: (now: number) => void): () => void {
  frames.add(f);
  if (!raf) {
    last = performance.now();
    raf = requestAnimationFrame(loop);
  }
  return () => {
    frames.delete(f);
  };
}

// --- Commandes -------------------------------------------------------------------------------

const CONTINUOUS = new Set([
  'setTempo', 'trim', 'eq', 'color', 'fader', 'stemGain', 'stemEq', 'crossfader', 'crossfaderCurve', 'masterGain',
  'boothGain', 'phonesGain', 'phonesMix', 'micGain', 'micEq', 'micReverb', 'samplerGain', 'wet', 'param', 'gain', 'pan', 'filter', 'swing',
  'trackGain', 'internalBpm', 'cutoff', 'release', 'echo',
]);

/** Identité d'un réglage continu : dans une file en attente, seule la dernière valeur compte. */
export function coalesceKey(c: EngineCmd): string | null {
  const { t, ...rest } = c.cmd as { t: string; [k: string]: unknown };
  if (!CONTINUOUS.has(t)) return null;
  const { value: _v, gain: _g, db: _d, sec: _s, bpm: _b, ...id } = rest;
  return JSON.stringify([c.target, 'deck' in c ? c.deck : null, t, id]);
}

export function coalesce(queue: EngineCmd[], c: EngineCmd): void {
  const prev = queue.at(-1);
  if (c.cmd.t === 'scratchMove' && prev?.cmd.t === 'scratchMove' && 'deck' in c && 'deck' in prev && prev.deck === c.deck) {
    // Déplacements relatifs : on additionne, sinon le disque glisserait sous la main.
    queue[queue.length - 1] = { target: 'deck', deck: c.deck, cmd: { t: 'scratchMove', sec: prev.cmd.sec + c.cmd.sec } };
    return;
  }
  const k = coalesceKey(c);
  // Uniquement la dernière : l'ordre avec les autres commandes doit rester exact.
  if (k && prev && coalesceKey(prev) === k) queue[queue.length - 1] = c;
  else queue.push(c);
}

const queue: EngineCmd[] = [];
let busy = false;
let onError: (m: string) => void = () => undefined;
export const setEngineErrorHandler = (f: (m: string) => void) => {
  onError = f;
};

// Un seul envoi à la fois : « appuyé » n'arrive jamais après « relâché ».
async function flush(): Promise<void> {
  if (busy) return;
  busy = true;
  while (queue.length) {
    const cmds = queue.splice(0, 200);
    try {
      await call({ op: 'engine', cmds });
    } catch (e) {
      onError(e instanceof Error ? e.message : String(e));
    }
  }
  busy = false;
}

export function send(...cmds: EngineCmd[]): void {
  cmds.forEach((c) => coalesce(queue, c));
  queueMicrotask(() => void flush());
}
export const deck = (d: number, cmd: DeckCmd) => send({ target: 'deck', deck: d, cmd });
export const mixer = (cmd: MixerCmd) => send({ target: 'mixer', cmd });
export const fx = (cmd: FxCmd) => send({ target: 'fx', cmd });
export const sampler = (cmd: SamplerCmd) => send({ target: 'sampler', cmd });
export const pattern = (cmd: PatternCmd) => send({ target: 'pattern', cmd });
export const jam = (cmd: JamCmd) => send({ target: 'jam', cmd });

/** Rang du bus dans `mirror.fx`, même ordre que `BusId::index` côté Rust. */
export function busIndex(b: BusId): number {
  switch (b.kind) {
    case 'deck': return b.index;
    case 'master': return 4;
    case 'mic': return 5;
    case 'sampler': return 6;
    case 'stem': return 7 + b.index;
  }
}
