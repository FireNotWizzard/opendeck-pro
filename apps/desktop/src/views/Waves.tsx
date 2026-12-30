import { Grid3x3, Minus, Plus } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { deck, deckOf, engineState, headOf } from '../lib/engine';
import { useDrop } from '../lib/drag';
import { clamp } from '../lib/format';
import { beatAt, eachBeat, placeAt } from '../lib/grid';
import { useCanvasSize, useFrame } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { lineAt, useLyrics } from '../lib/lyrics';
import { fail } from '../lib/overlay';
import { prefs, usePrefs } from '../lib/prefs';
import { load, run, useApp } from '../lib/store';
import { newTaps, tap } from '../lib/tap';
import { CANVAS_FONT, SECTION_COLORS, STEM_COLORS, cueColor, useDeckPaint, useDeckStyle } from '../lib/theme';
import { WaveRenderer, forgetWave, loadWave, type Wave } from '../lib/waveform';
import type { Cue, DeckInfo, DeckState } from '../lib/types';
import { ZOOMS, shownSecs, visibleSecs, wheelZoom, zoomBy } from '../lib/zoom';
import { Btn } from '../ui/controls';

export const SECTIONS = () => ({ intro: 'Intro', verse: tr('Couplet', 'Verse'), build: tr('Montée', 'Build'), drop: 'Drop', break: 'Break', outro: 'Outro' });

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
  // Au bas du bandeau : les phrases, et juste au-dessus la présence de la voix.
  const low = info.vocals.length ? band * 2 : band;
  for (const x of info.sections) {
    if (x.end < from || x.start > to) continue;
    const a = Math.max(-2, at(x.start));
    const b = Math.min(len + 2, at(x.end));
    g.fillStyle = SECTION_COLORS[x.kind];
    g.globalAlpha = 0.8;
    rect(a, cross - band, b - a - 2 * dpr, band);
    g.globalAlpha = 1;
    // Le nom de la phrase, posé à son début ; il reste au bord tant qu'elle est à l'écran.
    const name = SECTIONS()[x.kind].toUpperCase();
    const wide = g.measureText(name).width + 10 * dpr;
    if (!vertical && b - a > wide + 4 * dpr && cross > 44 * dpr) {
      const left = Math.max(a, 0);
      g.fillStyle = SECTION_COLORS[x.kind];
      g.fillRect(left, cross - low - 14 * dpr, wide, 14 * dpr);
      g.fillStyle = '#fff';
      g.fillText(name, left + 5 * dpr, cross - low - 6.5 * dpr);
    }
  }
  g.fillStyle = STEM_COLORS[0] ?? '';
  for (const [a, b] of info.vocals) {
    if (b < from || a > to) continue;
    const x = Math.max(-2, at(a));
    rect(x, cross - low + dpr, Math.min(len + 2, at(b)) - x, band - dpr);
  }

  // Assez de place pour chaque temps, sinon une ligne par mesure, puis toutes les quatre mesures.
  const beatPx = ((at(1) - at(0)) * 60) / (info.anchors[0]?.bpm ?? 120);
  const every = beatPx > 14 * dpr ? 1 : beatPx > 4 * dpr ? 4 : 16;
  eachBeat(info.anchors, from, to, every, (sec, beat) => {
    const x = Math.round(at(sec));
    const bar = beat % 4 === 0;
    const phrase = beat % 16 === 0;
    g.fillStyle = bar ? `rgba(${ink},${phrase ? 0.6 : 0.34})` : `rgba(${ink},.15)`;
    rect(x, bar ? 0 : cross * 0.3, bar ? Math.max(1, Math.round(1.5 * dpr)) : Math.max(1, dpr), bar ? cross - low : cross * 0.4);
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
    rect(at(a), 0, at(b) - at(a), cross - low);
    g.globalAlpha = 1;
  };
  if (s.loopIn !== null && s.loopOut !== null && s.loopOut > from && s.loopIn < to) {
    zone(s.loopIn, s.loopOut, s.loopActive ? o.color : `rgb(${ink})`, s.loopActive ? 0.24 : 0.09);
    g.fillStyle = s.loopActive ? o.color : `rgba(${ink},.5)`;
    for (const e of [s.loopIn, s.loopOut]) rect(at(e) - dpr, 0, 2 * dpr, cross - low);
  }

  const mark = (c: Cue | null, i: number, sec: number, name: string) => {
    if (sec < from - 1 || sec > to) return;
    const x = Math.round(at(sec));
    const color = cueColor(c?.color, i);
    g.fillStyle = color;
    rect(x - dpr, 0, 2 * dpr, cross - low);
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
      g.moveTo(cross - low, x);
      g.lineTo(cross - low - 8 * dpr, x - 5 * dpr);
      g.lineTo(cross - low - 8 * dpr, x + 5 * dpr);
    } else {
      g.moveTo(x, cross - low - 8 * dpr);
      g.lineTo(x - 5 * dpr, cross - low);
      g.lineTo(x + 5 * dpr, cross - low);
    }
    g.fill();
  }
  if (s.slipPosition !== null) {
    g.fillStyle = `rgba(${ink},.55)`;
    rect(at(s.slipPosition), 0, 1.5 * dpr, cross);
  }
}

/** Bandeaux empilés sur une même ligne de lecture, avec leur zoom et l'accès à la grille. */
export function Waves({ decks }: { decks: number[] }) {
  const bars = usePrefs((s) => s.bars);
  const [grid, setGrid] = useState(false);
  const shown = tr(`${bars} mes.`, `${bars} bars`);
  return (
    <div className="waves">
      {decks.map((d) => <WaveStrip key={d} d={d} grid={grid} />)}
      <div className="wave-tools" role="group" aria-label={tr('Zoom des formes d’onde', 'Waveform zoom')}>
        <Btn small on={grid} onClick={() => setGrid(!grid)} title={tr('Corriger la grille rythmique et taper le tempo', 'Edit the beatgrid and tap the tempo')}><Grid3x3 size={13} /></Btn>
        <Btn small disabled={bars >= (ZOOMS.at(-1) ?? 32)} onClick={() => zoomBy(-1)} title={tr('Voir plus de mesures', 'Show more bars')}><Minus size={13} /></Btn>
        <output title={tr('Mesures visibles', 'Visible bars')}>{shown}</output>
        <Btn small disabled={bars <= ZOOMS[0]} onClick={() => zoomBy(1)} title={tr('Voir moins de mesures', 'Show fewer bars')}><Plus size={13} /></Btn>
      </div>
    </div>
  );
}

function WaveStrip({ d, grid }: { d: number; grid: boolean }) {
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
  const count = useRef<HTMLSpanElement>(null);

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

  useFrame((now) => {
    const [cg, co] = [glRef.current, ovRef.current];
    const g = co?.getContext('2d');
    if (!cg || !co || !g || !info || !renderer.current) return;
    const s = deckOf(engineState(), d);
    const p = prefs();
    const dpr = co.width / Math.max(1, co.clientWidth);
    // Échelle en temps réel et non en temps du morceau : deux decks calés ont leurs temps alignés à l'écran.
    const len = vertical ? co.height : co.width;
    const pps = len / visibleSecs(now) / clamp(s.tempo || 1, 0.25, 4);
    const sec = headOf(d);
    const at = (t: number) => len / 2 + (t - sec) * pps;
    const eq = (b: 0 | 1 | 2) => (p.eqWave ? ((s.eqKill >> b) & 1 ? 0.04 : clamp(s.eq[b], 0.04, 1.6)) : 1);
    renderer.current.setWave(wave);
    renderer.current.draw({ sec, head: 0.5, pxPerSec: pps, vertical, eq: [eq(0), eq(1), eq(2)], paint, bands: p.bands });
    if (info.track) {
      overlay({ g, w: co.width, h: co.height, dpr, vertical, at, day: p.day, color: p.colors[d as 0] }, info, s, sec - len / 2 / pps, sec + len / 2 / pps);
    } else return g.clearRect(0, 0, co.width, co.height);
    g.fillStyle = p.day ? '#14161a' : '#fff';
    if (vertical) g.fillRect(0, len / 2 - 0.75 * dpr, co.width, 1.5 * dpr);
    else g.fillRect(len / 2 - 0.75 * dpr, 0, 1.5 * dpr, co.height);
    const text = placeAt(info.anchors, info.sections, sec)?.text ?? '';
    if (count.current && count.current.textContent !== text) count.current.textContent = text;
  });

  const drop = useDrop<HTMLDivElement>((p) => p.kind === 'tracks', (p) => p.kind === 'tracks' && p.ids[0] !== undefined && void load(d, p.ids[0]));
  const style = useDeckStyle(d);
  const empty = !info?.track;
  const strip = usePrefs((s) => s.lyricStrip);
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
        deck(d, { t: 'scratchMove', sec: ((h.x - x) * clamp(s.tempo || 1, 0.25, 4) * shownSecs()) / Math.max(1, vertical ? e.currentTarget.clientHeight : e.currentTarget.clientWidth) });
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
      onWheel={wheelZoom}
    >
      <canvas ref={(c) => {
        glRef.current = c;
        sizeGl(c);
      }} />
      <canvas ref={(c) => {
        ovRef.current = c;
        sizeOv(c);
      }} aria-label={tr(`Forme d’onde du deck ${d + 1}`, `Deck ${d + 1} waveform`)} role="img" />
      <span className="wave-tag"><b className="deck-no">{d + 1}</b>{!empty && <span ref={count} className="wave-count" title={tr('Phrase, mesure, temps', 'Phrase, bar, beat')} data-testid={`place-${d}`} />}</span>
      {grid && !empty && <div className="wave-grid" onPointerDown={(e) => e.stopPropagation()}><GridTools d={d} /></div>}
      {strip && info?.track && <LyricLine d={d} id={info.track.id} />}
      {empty && <span className="wave-note">{tr('Glissez un morceau ici', 'Drop a track here')}</span>}
      {pending && !info.decoding && <span className="wave-note">{info.track?.analyzed ? tr('Lecture de la forme d’onde', 'Loading waveform') : tr('Analyse en cours', 'Analyzing')}</span>}
    </div>
  );
}

/** Ligne chantée en ce moment, posée au bas de l'onde. */
function LyricLine({ d, id }: { d: number; id: number }) {
  const { lyrics } = useLyrics(id);
  const ref = useRef<HTMLSpanElement>(null);
  useFrame(() => {
    const el = ref.current;
    if (!el) return;
    const text = lyrics?.synced ? (lyrics.lines[lineAt(lyrics.lines, headOf(d))]?.text ?? '') : '';
    if (el.textContent !== text) el.textContent = text;
  });
  return <span ref={ref} className="wave-lyric" data-testid={`lyric-${d}`} />;
}

/** Tempo tapé à l'oreille ; la grille le prend quand les appuis s'arrêtent. */
function TapTempo({ d }: { d: number }) {
  const taps = useRef(newTaps());
  const timer = useRef(0);
  const [bpm, setBpm] = useState<number | null>(null);
  const [beating, setBeating] = useState(false);
  useEffect(() => () => clearTimeout(timer.current), []);
  const hit = () => {
    // Ce que l'on entend est le tempo du morceau multiplié par la vitesse du deck.
    const heard = tap(taps.current, performance.now());
    const own = heard && heard / clamp(deckOf(engineState(), d).tempo || 1, 0.25, 4);
    setBeating(true);
    setBpm(own);
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      taps.current = newTaps();
      setBeating(false);
      setBpm(null);
      if (own) void run({ op: 'grid', deck: d, edit: { edit: 'bpm', bpm: Math.round(own * 100) / 100 } });
    }, 1_500);
  };
  return <Btn small press={hit} on={beating} title={tr('Taper le tempo en rythme, au moins quatre fois ; la grille suit une seconde après le dernier appui', 'Tap along at least four times; the grid follows a second after the last tap')}>{bpm ? num(bpm, 1) : beating ? '…' : 'Tap'}</Btn>;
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
      <TapTempo d={d} />
    </div>
  );
}
