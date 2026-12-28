import { useEffect, useRef, useState } from 'react';
import { deck, deckOf, engineState, headOf } from '../lib/engine';
import { useDrop } from '../lib/drag';
import { clamp } from '../lib/format';
import { beatAt, eachBeat } from '../lib/grid';
import { useCanvasSize, useFrame } from '../lib/hooks';
import { tr } from '../lib/i18n';
import { fail } from '../lib/overlay';
import { prefs, setPrefs, usePrefs } from '../lib/prefs';
import { load, run, useApp } from '../lib/store';
import { CANVAS_FONT, SECTION_COLORS, cueColor, useDeckPaint, useDeckStyle } from '../lib/theme';
import { WaveRenderer, forgetWave, loadWave, type Wave } from '../lib/waveform';
import type { Cue, DeckInfo, DeckState } from '../lib/types';

const SECTIONS = () => ({ intro: 'Intro', verse: tr('Couplet', 'Verse'), build: tr('Montée', 'Build'), drop: 'Drop', break: 'Break', outro: 'Outro' });

/** Forme d'onde d'un morceau ; relue quand l'analyse vient de se terminer. */
export function useWave(id: number | null, ready: boolean, overview = false): Wave | null {
  const [w, setW] = useState<{ id: number; wave: Wave | null } | null>(null);
  useEffect(() => {
    if (id === null) return;
    let live = true;
    if (!ready) forgetWave(id);
    loadWave(id, overview).then((wave) => live && setW({ id, wave })).catch(fail);
    return () => {
      live = false;
    };
  }, [id, ready, overview]);
  return w && w.id === id ? w.wave : null;
}

interface Draw {
  g: CanvasRenderingContext2D;
  w: number;
  h: number;
  dpr: number;
  vertical: boolean;
  /** Position sur l'axe du temps, en pixels. */
  at: (sec: number) => number;
  day: boolean;
  color: string;
}

function overlay(o: Draw, info: DeckInfo, s: DeckState, from: number, to: number): void {
  const { g, dpr, vertical, at, day } = o;
  const len = vertical ? o.h : o.w;
  const cross = vertical ? o.w : o.h;
  const rect = (a: number, c: number, la: number, lc: number) => (vertical ? g.fillRect(c, a, lc, la) : g.fillRect(a, c, la, lc));
  const ink = day ? '20,22,26' : '255,255,255';
  g.clearRect(0, 0, o.w, o.h);
  g.font = `500 ${10 * dpr}px ${CANVAS_FONT}`;
  g.textBaseline = 'middle';

  const band = 3 * dpr;
  for (const x of info.sections) {
    if (x.end < from || x.start > to) continue;
    const a = Math.max(-2, at(x.start));
    const b = Math.min(len + 2, at(x.end));
    g.fillStyle = SECTION_COLORS[x.kind];
    g.globalAlpha = 0.8;
    rect(a, cross - band, b - a - 2 * dpr, band);
    g.globalAlpha = 1;
    if (!vertical && b - a > 60 * dpr && cross > 60 * dpr) {
      g.fillStyle = `rgba(${ink},.5)`;
      g.fillText(SECTIONS()[x.kind], Math.max(a, 0) + 8 * dpr, cross - band - 9 * dpr);
    }
  }

  // Assez de place pour chaque temps, sinon une ligne par mesure, puis toutes les quatre mesures.
  const beatPx = ((at(1) - at(0)) * 60) / (info.anchors[0]?.bpm ?? 120);
  const every = beatPx > 14 * dpr ? 1 : beatPx > 4 * dpr ? 4 : 16;
  eachBeat(info.anchors, from, to, every, (sec, beat) => {
    const x = Math.round(at(sec));
    const bar = beat % 4 === 0;
    const phrase = beat % 16 === 0;
    g.fillStyle = bar ? `rgba(${ink},${phrase ? 0.42 : 0.2})` : `rgba(${ink},.1)`;
    rect(x, bar ? 0 : cross * 0.36, Math.max(1, dpr), bar ? cross - band : cross * 0.28);
    if (phrase && beatPx * 16 > 36 * dpr) {
      g.fillStyle = `rgba(${ink},.6)`;
      const n = String(Math.floor(beat / 4) + 1);
      if (vertical) g.fillText(n, 4 * dpr, x + 8 * dpr);
      else g.fillText(n, x + 4 * dpr, 8 * dpr);
    }
  });

  const zone = (a: number, b: number, color: string, alpha: number) => {
    g.globalAlpha = alpha;
    g.fillStyle = color;
    rect(at(a), 0, at(b) - at(a), cross - band);
    g.globalAlpha = 1;
  };
  if (s.loopIn !== null && s.loopOut !== null && s.loopOut > from && s.loopIn < to) {
    zone(s.loopIn, s.loopOut, s.loopActive ? o.color : `rgb(${ink})`, s.loopActive ? 0.24 : 0.09);
    g.fillStyle = s.loopActive ? o.color : `rgba(${ink},.5)`;
    for (const e of [s.loopIn, s.loopOut]) rect(at(e) - dpr, 0, 2 * dpr, cross - band);
  }

  const mark = (c: Cue | null, i: number, sec: number, name: string) => {
    if (sec < from - 1 || sec > to) return;
    const x = Math.round(at(sec));
    const color = cueColor(c?.color, i);
    g.fillStyle = color;
    rect(x - dpr, 0, 2 * dpr, cross - band);
    const text = name ? `${i + 1}  ${name}` : String(i + 1);
    const w = g.measureText(text).width + 10 * dpr;
    const [lx, ly] = vertical ? [cross - w, x] : [x, 0];
    g.beginPath();
    g.roundRect(lx, ly, w, 15 * dpr, vertical ? 0 : [0, 0, 4 * dpr, 0]);
    g.fill();
    g.fillStyle = '#0b0c0e';
    g.fillText(text, lx + 5 * dpr, ly + 8 * dpr);
  };
  s.hotcues.forEach((h, i) => {
    if (!h) return;
    const c = info.cues.find((x) => x.kind === 'hot' && x.idx === i) ?? null;
    if (h.loopSec > 0) zone(h.sec, h.sec + h.loopSec, cueColor(c?.color, i), 0.14);
    mark(c, i, h.sec, c?.name ?? '');
  });
  if (s.cuePoint > from && s.cuePoint < to) {
    g.fillStyle = day ? '#c96a00' : '#ffb224';
    const x = at(s.cuePoint);
    g.beginPath();
    if (vertical) {
      g.moveTo(cross - band, x);
      g.lineTo(cross - band - 8 * dpr, x - 5 * dpr);
      g.lineTo(cross - band - 8 * dpr, x + 5 * dpr);
    } else {
      g.moveTo(x, cross - band - 8 * dpr);
      g.lineTo(x - 5 * dpr, cross - band);
      g.lineTo(x + 5 * dpr, cross - band);
    }
    g.fill();
  }
  if (s.slipPosition !== null) {
    g.fillStyle = `rgba(${ink},.55)`;
    rect(at(s.slipPosition), 0, 1.5 * dpr, cross);
  }
}

export function WaveStrip({ d }: { d: number }) {
  const info = useApp((a) => a.decks[d]);
  const wave = useWave(info?.track?.id ?? null, info?.track?.analyzed ?? false);
  const paint = useDeckPaint(d);
  const vertical = usePrefs((s) => s.vertical);
  const glRef = useRef<HTMLCanvasElement | null>(null);
  const ovRef = useRef<HTMLCanvasElement | null>(null);
  const renderer = useRef<WaveRenderer | null>(null);
  const sizeGl = useCanvasSize();
  const sizeOv = useCanvasSize();
  const hand = useRef<{ x: number; moved: boolean } | null>(null);

  useEffect(() => {
    if (!glRef.current) return;
    const r = new WaveRenderer(glRef.current);
    renderer.current = r;
    return () => {
      r.dispose();
      renderer.current = null;
    };
  }, []);
  useEffect(() => renderer.current?.setWave(wave), [wave]);

  useFrame(() => {
    const [cg, co] = [glRef.current, ovRef.current];
    const g = co?.getContext('2d');
    if (!cg || !co || !g || !info || !renderer.current) return;
    const s = deckOf(engineState(), d);
    const p = prefs();
    const dpr = co.width / Math.max(1, co.clientWidth);
    // Échelle en temps réel et non en temps du morceau : deux decks calés ont leurs temps alignés à l'écran.
    const pps = (p.zoom * dpr) / clamp(s.tempo || 1, 0.25, 4);
    const sec = headOf(d);
    const len = vertical ? co.height : co.width;
    const at = (t: number) => len / 2 + (t - sec) * pps;
    const eq = (b: 0 | 1 | 2) => (p.eqWave ? ((s.eqKill >> b) & 1 ? 0.04 : clamp(s.eq[b], 0.04, 1.6)) : 1);
    renderer.current.setWave(wave);
    renderer.current.draw({ sec, head: 0.5, pxPerSec: pps, vertical, gain: 1.25 * (info.track?.autoGain ?? 1), eq: [eq(0), eq(1), eq(2)], paint, bands: p.bands });
    if (info.track) {
      overlay({ g, w: co.width, h: co.height, dpr, vertical, at, day: p.day, color: p.colors[d as 0] }, info, s, sec - len / 2 / pps, sec + len / 2 / pps);
    } else return g.clearRect(0, 0, co.width, co.height);
    g.fillStyle = p.day ? '#14161a' : '#fff';
    if (vertical) g.fillRect(0, len / 2 - 0.75 * dpr, co.width, 1.5 * dpr);
    else g.fillRect(len / 2 - 0.75 * dpr, 0, 1.5 * dpr, co.height);
  });

  const drop = useDrop<HTMLDivElement>((p) => p.kind === 'tracks', (p) => p.kind === 'tracks' && p.ids[0] !== undefined && void load(d, p.ids[0]));
  const style = useDeckStyle(d);
  const empty = !info?.track;
  const pending = !empty && !wave;
  return (
    <div
      ref={drop} className="wave" style={style} data-files={`deck:${d}`}
      onPointerDown={(e) => {
        if (e.button !== 0 || empty) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        hand.current = { x: vertical ? e.clientY : e.clientX, moved: false };
      }}
      onPointerMove={(e) => {
        const h = hand.current;
        if (!h) return;
        const x = vertical ? e.clientY : e.clientX;
        if (!h.moved) {
          if (Math.abs(x - h.x) < 3) return;
          h.moved = true;
          deck(d, { t: 'scratchBegin' });
        }
        const s = deckOf(engineState(), d);
        deck(d, { t: 'scratchMove', sec: ((h.x - x) * clamp(s.tempo || 1, 0.25, 4)) / prefs().zoom });
        h.x = x;
      }}
      onPointerUp={() => {
        if (hand.current?.moved) deck(d, { t: 'scratchEnd' });
        hand.current = null;
      }}
      onPointerCancel={() => {
        if (hand.current?.moved) deck(d, { t: 'scratchEnd' });
        hand.current = null;
      }}
      onWheel={(e) => setPrefs({ zoom: clamp(prefs().zoom * (e.deltaY > 0 ? 0.88 : 1.14), 12, 600) })}
    >
      <canvas ref={(c) => {
        glRef.current = c;
        sizeGl(c);
      }} />
      <canvas ref={(c) => {
        ovRef.current = c;
        sizeOv(c);
      }} aria-label={tr(`Forme d’onde du deck ${d + 1}`, `Deck ${d + 1} waveform`)} role="img" />
      <span className="wave-tag"><b className="deck-no">{d + 1}</b></span>
      {empty && <span className="wave-note">{tr('Glissez un morceau ici', 'Drop a track here')}</span>}
      {pending && !info.decoding && <span className="wave-note">{info.track?.analyzed ? tr('Lecture de la forme d’onde', 'Loading waveform') : tr('Analyse en cours', 'Analyzing')}</span>}
    </div>
  );
}

/** Correction de la grille, au point de lecture. */
export function GridTools({ d }: { d: number }) {
  const edit = (e: Record<string, unknown>) => void run({ op: 'grid', deck: d, edit: e });
  const info = useApp((a) => a.decks[d]);
  if (!info?.track) return null;
  const beat = beatAt(info.anchors, headOf(d));
  return (
    <div className="grid-tools" role="group" aria-label={tr('Grille rythmique', 'Beatgrid')}>
      <button type="button" className="btn small" onClick={() => edit({ edit: 'shift', ms: -5 })} title={tr('Décaler de 5 ms vers la gauche', 'Shift 5 ms left')}>◂ 5 ms</button>
      <button type="button" className="btn small" onClick={() => edit({ edit: 'shift', ms: 5 })} title={tr('Décaler de 5 ms vers la droite', 'Shift 5 ms right')}>5 ms ▸</button>
      <button type="button" className="btn small" onClick={() => edit({ edit: 'downbeat' })} title={tr('Le point de lecture devient le premier temps', 'Playhead becomes beat one')}>1.1</button>
      <button type="button" className="btn small" disabled={beat === null} onClick={() => edit({ edit: 'scale', factor: 0.5 })}>/ 2</button>
      <button type="button" className="btn small" disabled={beat === null} onClick={() => edit({ edit: 'scale', factor: 2 })}>x 2</button>
      <button type="button" className="btn small" disabled={beat === null} onClick={() => edit({ edit: 'anchor' })} title={tr('Repère de tempo variable au point de lecture', 'Variable tempo marker at playhead')}>{tr('Repère', 'Anchor')}</button>
    </div>
  );
}
