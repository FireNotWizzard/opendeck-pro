import { AudioLines, ChevronDown, Ellipsis, Headphones, Lock, LockOpen, Magnet, Minus, Pause, Play, Plus, Repeat, RotateCcw } from 'lucide-react';
import { memo, useEffect, useRef, useState } from 'react';
import { hotcue, matchKey, openSettings, toggleLoop, toggleSync } from '../lib/actions';
import { keyColor, musical, name as camName, parse, shift } from '../lib/camelot';
import { useDrop } from '../lib/drag';
import { deck, deckOf, engineState, fx, headOf, sampler, useDeck, useEngine } from '../lib/engine';
import { beats as beatText, bpm, clamp, percent, time } from '../lib/format';
import { useCanvasSize, useFit, useFrame } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { askColor, menuUnder, openMenu, prompt, type MenuItem } from '../lib/overlay';
import { prefs, setPrefs, usePrefs, type PadMode } from '../lib/prefs';
import { useCover, useThumb } from '../lib/cover';
import { appState, load, patchSettings, run, useApp, useSettings, useStore } from '../lib/store';
import { SECTION_COLORS, STEM_COLORS, cueColor, useDeckPaint, useDeckStyle } from '../lib/theme';
import { drawOverview } from '../lib/waveform';
import { Btn, Fader, Hold, Seg, cx } from '../ui/controls';
import { DRUMS, INSTRUMENTAL, VOCALS, deckLabel, nextListen, present, toggleOnly } from '../lib/stems';
import { StemEngine } from '../ui/StemEngine';
import { BeatGuide } from './BeatGuide';
import { nameOf, presetMenu } from './Fx';
import { GridTools, useWave } from './Waves';

/** Les quatre modes de tous les jours, puis ceux du menu « Plus ». */
export const PAD_MODES = (): { v: PadMode; label: string }[] => [
  { v: 'cue', label: tr('Repères', 'Cues') },
  { v: 'auto', label: tr('Boucles', 'Loops') },
  { v: 'roll', label: 'Roll' },
  { v: 'stems', label: 'Stems' },
  { v: 'loops', label: tr('Boucles gardées', 'Saved loops') },
  { v: 'slicer', label: 'Slicer' },
  { v: 'jump', label: tr('Sauts', 'Jumps') },
  { v: 'pitch', label: tr('Mélodie', 'Pitch play') },
  { v: 'sampler', label: 'Sampler' },
  { v: 'padfx', label: 'Pad FX' },
  { v: 'cueloop', label: tr('Repères en boucle', 'Cue loops') },
  { v: 'vinyl', label: tr('Frein et backspin', 'Brake and backspin') },
];
/** Durées de frein et de backspin, en temps. */
const SPINS = [1, 2, 4];
const MAIN_MODES: PadMode[] = ['cue', 'auto', 'roll', 'stems'];
/** Ordre des onglets de l'écran « 2-Deck Pro ». */
const PRO_MODES: PadMode[] = ['cue', 'padfx', 'jump', 'sampler', 'stems', 'roll'];
/** Pads gardés sur une seule rangée : les longueurs et les sauts les plus courants, sinon les quatre premiers. */
const FOUR: Partial<Record<PadMode, number>> = { auto: 3, roll: 1, jump: 2, pitch: 3 };
const AUTO = [0.125, 0.25, 0.5, 1, 2, 4, 8, 16];
const ROLLS = [1 / 16, 0.125, 0.25, 0.5, 1, 2];
const JUMPS = [-16, -8, -4, -1, 1, 4, 8, 16];
export const STEPS = [1 / 32, 1 / 16, 1 / 8, 1 / 4, 1 / 2, 1, 2, 4, 8, 16, 32, 64];

export function KeyChip({ camelot, semis = 0 }: { camelot: string | null; semis?: number }) {
  const notation = usePrefs((s) => s.keyNotation);
  const day = usePrefs((s) => s.day);
  const c = parse(camelot);
  if (!c) return <span className="key">--</span>;
  const k = shift(c, semis);
  return (
    <span className="key" style={{ color: keyColor(k, day) }} title={`${camName(k)} · ${musical(k)}`}>
      {notation === 'camelot' ? camName(k) : musical(k)}
    </span>
  );
}

/** Vue d'ensemble : silhouette, sections, repères, position ; un clic déplace la lecture. */
export const Overview = memo(function Overview({ d }: { d: number }) {
  const info = useApp((a) => a.decks[d]);
  const w = useWave(info?.track?.id ?? null, info?.track?.analyzed ?? false, true);
  const paint = useDeckPaint(d);
  const day = usePrefs((s) => s.day);
  const back = useRef<HTMLCanvasElement | null>(null);
  const front = useRef<HTMLCanvasElement | null>(null);
  const redraw = () => back.current && drawOverview(back.current, w, paint);
  const sizeBack = useCanvasSize(redraw);
  const sizeFront = useCanvasSize();
  const redrawRef = useRef(redraw);
  useEffect(() => {
    redrawRef.current = redraw;
    redrawRef.current();
  });
  const dur = info?.track?.duration ?? 0;
  useFrame(() => {
    const c = front.current;
    const g = c?.getContext('2d');
    if (!c || !g) return;
    g.clearRect(0, 0, c.width, c.height);
    const s = deckOf(engineState(), d);
    const end = info?.track ? (engineState().guide[d]?.ending ?? 0) : 0;
    if (end) c.dataset.end = String(end);
    else delete c.dataset.end;
    const total = s.duration || dur;
    if (!info?.track || total <= 0) return;
    const r = c.width / Math.max(1, c.clientWidth);
    const x = (t: number) => (t / total) * c.width;
    const h = c.height;
    for (const k of info.sections) {
      g.fillStyle = SECTION_COLORS[k.kind];
      g.fillRect(x(k.start), h - 2 * r, Math.max(1, x(k.end) - x(k.start) - 2 * r), 2 * r);
    }
    g.fillStyle = STEM_COLORS[0] ?? '';
    for (const [a, b] of info.vocals) g.fillRect(x(a), h - 4.5 * r, Math.max(r, x(b) - x(a)), 1.5 * r);
    const pos = x(headOf(d));
    g.fillStyle = day ? 'rgba(251,251,252,.68)' : 'rgba(18,19,23,.68)';
    g.fillRect(0, 0, pos, h - 4.5 * r);
    if (s.loopIn !== null && s.loopOut !== null) {
      g.fillStyle = s.loopActive ? prefs().colors[d as 0] : 'rgba(140,146,154,.6)';
      g.globalAlpha = 0.45;
      g.fillRect(x(s.loopIn), 0, Math.max(2 * r, x(s.loopOut) - x(s.loopIn)), h);
      g.globalAlpha = 1;
    }
    s.hotcues.forEach((q, i) => {
      if (!q) return;
      g.fillStyle = cueColor(info.cues.find((y) => y.kind === 'hot' && y.idx === i)?.color, i);
      g.fillRect(x(q.sec) - 0.75 * r, 0, 1.5 * r, h - 4 * r);
      g.beginPath();
      g.arc(x(q.sec), 3 * r, 3 * r, 0, Math.PI * 2);
      g.fill();
    });
    g.fillStyle = day ? '#14161a' : '#fff';
    g.fillRect(pos - 0.75 * r, 0, 1.5 * r, h);
  });
  const seek = (e: React.PointerEvent) => {
    const r = e.currentTarget.getBoundingClientRect();
    const s = deckOf(engineState(), d);
    if (info?.track) deck(d, { t: 'seek', sec: clamp((e.clientX - r.left) / r.width, 0, 1) * (s.duration || dur) });
  };
  return (
    <div
      className="overview" onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        seek(e);
      }}
      onPointerMove={(e) => e.buttons & 1 && !deckOf(engineState(), d).playing && seek(e)}
    >
      <canvas ref={(c) => {
        back.current = c;
        sizeBack(c);
      }} />
      <canvas role="img" aria-label={tr('Vue d’ensemble du morceau', 'Track overview')} ref={(c) => {
        front.current = c;
        sizeFront(c);
      }} />
    </div>
  );
});

/** Plateau : la pochette tourne à 33 tours et se scratche à la souris ; l'anneau montre l'avancement. */
export const TURN = 60 / (100 / 3);
const RING = 2 * Math.PI * 48.6;
/** Gestes d'un plateau : le tourner scratche, à la vitesse d'un disque de 33 tours. */
export function useSpin(d: number, on: boolean) {
  const hand = useRef<number | null>(null);
  const angle = (e: React.PointerEvent) => {
    const r = e.currentTarget.getBoundingClientRect();
    return Math.atan2(e.clientY - r.top - r.height / 2, e.clientX - r.left - r.width / 2);
  };
  const end = () => {
    if (hand.current !== null) deck(d, { t: 'scratchEnd' });
    hand.current = null;
  };
  return {
    onPointerDown: (e: React.PointerEvent) => {
      if (e.button !== 0 || !on) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      hand.current = angle(e);
      deck(d, { t: 'scratchBegin' });
    },
    onPointerMove: (e: React.PointerEvent) => {
      if (hand.current === null) return;
      const a = angle(e);
      let da = a - hand.current;
      if (da > Math.PI) da -= Math.PI * 2;
      if (da < -Math.PI) da += Math.PI * 2;
      hand.current = a;
      deck(d, { t: 'scratchMove', sec: (da / (Math.PI * 2)) * TURN });
    },
    onPointerUp: end,
    onPointerCancel: end,
  };
}

function Platter({ d }: { d: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const ring = useRef<SVGCircleElement>(null);
  const track = useApp((a) => a.decks[d]?.track ?? null);
  const cover = useCover(track?.id ?? null);
  useFrame(() => {
    const s = deckOf(engineState(), d);
    const p = headOf(d);
    ref.current?.style.setProperty('--turn', `${(((p / TURN) % 1) * 360).toFixed(2)}deg`);
    ring.current?.setAttribute('stroke-dashoffset', String(s.duration > 0 ? RING * (1 - clamp(p / s.duration, 0, 1)) : RING));
  });
  const spin = useSpin(d, !!track);
  return (
    <div
      ref={ref} className="platter" role="img" aria-label={tr('Plateau, à faire tourner pour scratcher', 'Platter, spin to scratch')}
      {...spin}
    >
      <svg viewBox="0 0 100 100" aria-hidden>
        <circle className="ring-bg" cx="50" cy="50" r="48.6" />
        {track && <circle ref={ring} className="ring" cx="50" cy="50" r="48.6" strokeDasharray={RING} strokeDashoffset={RING} transform="rotate(-90 50 50)" />}
      </svg>
      <div className="disc">
        {cover ? <div className="disc-art" style={{ backgroundImage: `url(${cover})` }} /> : track && <div className="disc-label" />}
        {track && <i />}
      </div>
    </div>
  );
}

/** Pochette de l'en-tête, visible quand le plateau ne l'est pas. */
function DeckCover({ d }: { d: number }) {
  const url = useThumb(useApp((a) => a.decks[d]?.track?.id ?? null));
  return url && <span className="deck-art" style={{ backgroundImage: `url(${url})` }} />;
}

export function DeckTitle({ d }: { d: number }) {
  const info = useApp((a) => a.decks[d]);
  const t = info?.track;
  const st = info?.stems;
  return (
    <div className="deck-title">
      <strong title={t?.title}>{t ? t.title : info?.decoding ? tr('Chargement', 'Loading') : tr('Aucun morceau', 'No track')}</strong>
      <span title={t?.artist}>{st?.state === 'working' ? <span className="stem-state"><i className="spin" /> {tr('Séparation', 'Separating')} {percent(st.progress)}</span> : t?.artist || (t ? tr('Artiste inconnu', 'Unknown artist') : tr('Glissez-en un depuis la bibliothèque', 'Drag one from the library'))}</span>
    </div>
  );
}

export function deckMenu(d: number): MenuItem[] {
  const t = appState().decks[d]?.track;
  const { leader } = deckOf(engineState(), d);
  return [
    { label: tr('Éjecter', 'Eject'), run: () => void run({ op: 'eject', deck: d }) },
    { label: tr('Analyser de nouveau', 'Analyze again'), run: () => t && void run({ op: 'analyze', ids: [t.id], unlock: true }) },
    { label: tr('Séparer les stems', 'Separate stems'), run: () => void run({ op: 'stemsStart', deck: d }) },
    { sep: true, label: '' },
    { label: tr('Placer le CUE ici', 'Set CUE here'), run: () => deck(d, { t: 'setCuePoint', sec: headOf(d) }) },
    { label: tr('Piloter le tempo général', 'Lead the master tempo'), checked: leader, run: () => deck(d, { t: 'setLeader' }) },
    { sep: true, label: '' },
    { label: tr('Suggestions pour enchaîner', 'Suggest next track'), run: () => {
      useStore.setState({ focusDeck: d });
      setPrefs({ dock: 'assistant' });
    } },
  ];
}

function Header({ d }: { d: number }) {
  const info = useApp((a) => a.decks[d]);
  const live = useDeck(d, (s) => s.bpm);
  const tempo = useDeck(d, (s) => s.tempo);
  const semis = useDeck(d, (s) => s.keyShift);
  const remain = usePrefs((s) => s.remain);
  const t = info?.track;
  const st = info?.stems;
  return (
    <header className="deck-head">
      <button type="button" className="deck-no" onClick={(e) => menuUnder(e.currentTarget, deckMenu(d))} aria-label={tr(`Menu du deck ${d + 1}`, `Deck ${d + 1} menu`)}>
        {d + 1}
      </button>
      <DeckCover d={d} />
      <DeckTitle d={d} />
      <BeatGuide d={d} />
      {st && st.state === 'failed' && <span className="chip bad" title={st.message ?? ''}>Stems</span>}
      <div className="deck-num opt">
        <DeckClock d={d} />
        <span>{remain ? tr('restant', 'left') : tr('écoulé', 'elapsed')}</span>
      </div>
      <div className="deck-num">
        <b data-testid={`bpm-${d}`}>{t ? bpm(live || t.bpm, 2) || '--' : '--'}</b>
        <span>{t && Math.abs(tempo - 1) > 1e-4 ? `${tempo > 1 ? '+' : ''}${num((tempo - 1) * 100, 1)} %` : 'BPM'}</span>
      </div>
      <div className="deck-num">
        <KeyChip camelot={t?.camelot ?? null} semis={Math.round(semis)} />
        <span>{semis ? `${semis > 0 ? '+' : ''}${num(semis, 0)} ${tr('ton/2', 'st')}` : tr('tonalité', 'key')}</span>
      </div>
    </header>
  );
}

/** Sous le mot SYNC : écart avec le deck qui mène. Point au centre, temps et mesures tombent ensemble. */
function Phase({ d }: { d: number }) {
  const ref = useRef<HTMLSpanElement>(null);
  const dot = useRef<HTMLElement>(null);
  const shown = useRef(0);
  useFrame(() => {
    const p = deckOf(engineState(), d).phase;
    ref.current?.toggleAttribute('data-live', p !== null);
    if (p === null) return;
    // L'écart fait le tour de la mesure : d'un bord à l'autre, le point saute au lieu de traverser.
    shown.current = Math.abs(p - shown.current) > 2 ? p : shown.current + (p - shown.current) * 0.25;
    ref.current?.toggleAttribute('data-ok', Math.abs(shown.current) < 0.02);
    // Racine : les petits écarts, ceux qui comptent, se voient mieux.
    const x = Math.sign(shown.current) * Math.sqrt(Math.min(1, Math.abs(shown.current) / 2)) * 20;
    if (dot.current) dot.current.style.transform = `translateX(${x.toFixed(1)}px)`;
  });
  return <span ref={ref} className="phase" aria-hidden><i ref={dot} /></span>;
}

export function SyncBtn({ d }: { d: number }) {
  const sync = useDeck(d, (s) => s.sync);
  const syncKey = usePrefs((s) => s.syncKey);
  const track = useApp((a) => a.decks[d]?.track ?? null);
  // Sans grille, le calage attend la fin de l'analyse : on le montre plutôt que de laisser croire qu'il est fait.
  const wait = sync > 0 && !!track && !track.bpm;
  return (
    <Btn
      className={cx('sync-btn solid', wait && 'wait')} on={sync > 0} action={`deck${d + 1}.sync`}
      title={wait ? tr('Le calage se fera dès la fin de l’analyse', 'Will lock as soon as the analysis is done') : tr('Cale tempo, temps et mesure sur l’autre deck. Point au centre : c’est calé. Clic droit : options', 'Locks tempo, beat and bar to the other deck. Dot in the centre: locked. Right click: options')}
      press={() => toggleSync(d)}
      onContextMenu={(e) => openMenu(e, [
        { label: tr('Caler tempo, temps et mesure', 'Lock tempo, beat and bar'), checked: sync === 2, run: () => deck(d, { t: 'setSync', mode: 'smart' }) },
        { label: tr('Tempo seul', 'Tempo only'), checked: sync === 1, run: () => deck(d, { t: 'setSync', mode: 'simple' }) },
        { label: tr('Sans Sync', 'No sync'), checked: sync === 0, run: () => deck(d, { t: 'setSync', mode: 'off' }) },
        { sep: true, label: '' },
        { label: tr('Le Sync accorde aussi la tonalité', 'Sync also matches the key'), checked: syncKey, run: () => setPrefs({ syncKey: !syncKey }) },
      ])}
    >{sync === 1 ? 'TEMPO' : 'SYNC'}<Phase d={d} /></Btn>
  );
}

export function PlayCue({ d }: { d: number }) {
  const playing = useDeck(d, (s) => s.playing);
  const has = useApp((a) => !!a.decks[d]?.track);
  const id = `deck${d + 1}`;
  return (
    <>
      <Hold className="cue-btn" action={`${id}.cue`} title={tr('Maintenir pour écouter depuis le CUE', 'Hold to play from CUE')} onDown={() => deck(d, { t: 'cueDown' })} onUp={() => deck(d, { t: 'cueUp' })}>CUE</Hold>
      <Btn className={cx('play-btn solid', !has && 'idle')} on={playing} action={`${id}.play`} aria-label={playing ? tr('Pause', 'Pause') : tr('Lecture', 'Play')} press={() => deck(d, { t: 'togglePlay' })}>
        {playing ? <Pause size={18} fill="currentColor" strokeWidth={0} /> : <Play size={18} fill="currentColor" strokeWidth={0} />}
      </Btn>
    </>
  );
}

export const Transport = ({ d }: { d: number }) => <div className="transport"><PlayCue d={d} /><SyncBtn d={d} /></div>;

/** Change la longueur de boucle, et avec elle la boucle en cours. */
export function sizeLoop(d: number, beats: number): void {
  if (deckOf(engineState(), d).loopActive) deck(d, { t: 'loopScale', factor: beats / prefs().loopBeats });
  setPrefs({ loopBeats: beats });
}
export const jumpMenu = (): MenuItem[] => STEPS.map((b) => ({ label: beatText(b), checked: b === prefs().jumpBeats, run: () => setPrefs({ jumpBeats: b }) }));

export function Stepper({ value, set, label }: { value: number; set: (v: number) => void; label: string }) {
  const i = STEPS.reduce((b, x, k) => (Math.abs(x - value) < Math.abs((STEPS[b] ?? 1) - value) ? k : b), 0);
  return (
    <span className="stepper" role="group" aria-label={label}>
      <button type="button" aria-label={tr('Diviser', 'Halve')} disabled={i === 0} onPointerDown={(e) => e.button === 0 && set(STEPS[i - 1] ?? value)} onClick={(e) => e.detail === 0 && set(STEPS[i - 1] ?? value)}><Minus size={11} /></button>
      <b>{beatText(value)}</b>
      <button type="button" aria-label={tr('Doubler', 'Double')} disabled={i === STEPS.length - 1} onPointerDown={(e) => e.button === 0 && set(STEPS[i + 1] ?? value)} onClick={(e) => e.detail === 0 && set(STEPS[i + 1] ?? value)}><Plus size={11} /></button>
    </span>
  );
}

function flipMenu(d: number): MenuItem[] {
  const s = deckOf(engineState(), d);
  const info = appState().decks[d];
  return [
    { label: s.flipRecording ? tr('Arrêter l’enregistrement', 'Stop recording') : tr('Enregistrer les sauts de repères', 'Record cue jumps'), run: () => deck(d, { t: 'flipRecord', on: !s.flipRecording }) },
    { label: tr('Rejouer', 'Play'), disabled: !s.flipLen, checked: s.flipPlaying, run: () => deck(d, { t: 'flipPlay', on: !s.flipPlaying, looped: false }) },
    { label: tr('Rejouer en boucle', 'Play looped'), disabled: !s.flipLen, run: () => deck(d, { t: 'flipPlay', on: true, looped: true }) },
    { label: tr('Enregistrer sous…', 'Save as…'), disabled: !info?.flipReady, run: () => {
      void prompt(tr('Nom de la séquence', 'Sequence name'), `Flip ${(info?.flips.length ?? 0) + 1}`).then((name) => (name ? run({ op: 'flipSave', deck: d, name }) : null));
    } },
    { label: tr('Effacer', 'Clear'), disabled: !s.flipLen, run: () => deck(d, { t: 'flipClear' }) },
    ...(info?.flips.length ? [{ sep: true, label: '' }] : []),
    ...(info?.flips ?? []).map((f): MenuItem => ({
      label: f.name, hint: `${f.jumps} ${tr('sauts', 'jumps')}`,
      items: [
        { label: tr('Charger', 'Load'), run: () => void run({ op: 'flipLoad', deck: d, id: f.id }) },
        { label: tr('Supprimer', 'Delete'), danger: true, run: () => void run({ op: 'flipDelete', deck: d, id: f.id }) },
      ],
    })),
  ];
}

/** Outils plus rares d'un deck. */
export function toolMenu(d: number): MenuItem[] {
  const s = deckOf(engineState(), d);
  const { loopActive: active, slip, dvsMode: dvs, reverse: rev, flipRecording: rec, flipPlaying: flip } = s;
  const has = s.loopIn !== null && s.loopOut !== null;
  return [
    { label: tr('Reprendre la dernière boucle', 'Go back to the last loop'), disabled: !has || active, run: () => deck(d, { t: 'loopToggle' }) },
    { label: tr('Accorder avec l’autre deck', 'Match the other deck’s key'), run: () => matchKey(d) },
    { label: 'Slip', checked: slip, run: () => deck(d, { t: 'setSlip', on: !slip }) },
    { sep: true, label: '' },
    { label: tr('Jouer à l’envers', 'Play in reverse'), checked: rev, run: () => deck(d, { t: 'setReverse', on: !rev }) },
    { label: tr('Séquence de repères (Flip)', 'Cue sequence (Flip)'), checked: rec || flip, items: flipMenu(d) },
    { label: tr('Vinyle timecode (DVS)', 'Timecode vinyl (DVS)'), checked: dvs > 0, items: [
      { label: tr('Interne', 'Internal'), checked: dvs === 0, run: () => deck(d, { t: 'setDvs', mode: 'internal' }) },
      { label: tr('Vinyle relatif', 'Relative vinyl'), checked: dvs === 1, run: () => deck(d, { t: 'setDvs', mode: 'relative' }) },
      { label: tr('Vinyle absolu', 'Absolute vinyl'), checked: dvs === 2, run: () => deck(d, { t: 'setDvs', mode: 'absolute' }) },
    ] },
    { sep: true, label: '' },
    { label: tr('Réglages des decks…', 'Deck settings…'), run: () => openSettings('decks') },
  ];
}

/** Boucles, sauts, et le menu des outils plus rares. */
function Tools({ d }: { d: number }) {
  const active = useDeck(d, (s) => s.loopActive);
  const has = useDeck(d, (s) => s.loopIn !== null && s.loopOut !== null);
  const loop = usePrefs((s) => s.loopBeats);
  const jump = usePrefs((s) => s.jumpBeats);
  const [rec, flip, dvs, rev] = [useDeck(d, (s) => s.flipRecording), useDeck(d, (s) => s.flipPlaying), useDeck(d, (s) => s.dvsMode), useDeck(d, (s) => s.reverse)];
  const [grid, setGrid] = useState(false);
  const id = `deck${d + 1}`;
  return (
    <>
      <div className="tools">
        <span className="group">
          <Btn small press={() => deck(d, { t: 'loopIn' })} title={tr('Début de boucle', 'Loop in')}>IN</Btn>
          <Btn small press={() => deck(d, { t: 'loopOut' })} title={tr('Fin de boucle', 'Loop out')}>OUT</Btn>
          <Btn small on={active} action={`${id}.loop`} aria-label={tr('Boucle', 'Loop')} press={() => toggleLoop(d)} title={tr('Boucle automatique', 'Auto loop')}><Repeat size={13} /></Btn>
          <Stepper label={tr('Longueur de boucle, en temps', 'Loop length in beats')} value={loop} set={(v) => sizeLoop(d, v)} />
          <Btn small className="reloop" disabled={!has || active} aria-label={tr('Reprendre la boucle', 'Reloop')} title={tr('Reprendre la dernière boucle', 'Go back to the last loop')} press={() => deck(d, { t: 'loopToggle' })}><RotateCcw size={12} /></Btn>
        </span>
        <span className="group">
          <Btn small action={`${id}.jumpBack`} aria-label={tr('Saut arrière', 'Jump back')} title={tr('Saut arrière', 'Jump back')} press={() => deck(d, { t: 'beatJump', beats: -jump })}>◂</Btn>
          <Btn small aria-label={tr('Longueur de saut, en temps', 'Jump length in beats')} title={tr('Longueur de saut, en temps', 'Jump length in beats')} onClick={(e) => menuUnder(e.currentTarget, jumpMenu())}>{beatText(jump)}</Btn>
          <Btn small action={`${id}.jumpFwd`} aria-label={tr('Saut avant', 'Jump forward')} title={tr('Saut avant', 'Jump forward')} press={() => deck(d, { t: 'beatJump', beats: jump })}>▸</Btn>
        </span>
        <span className="grow" />
        <Btn small className="square" on={rec || flip || grid || rev || dvs > 0} tone={rec ? 'danger' : undefined} aria-label={tr('Plus d’outils', 'More tools')} title={tr('Grille rythmique, sens inverse, séquences, vinyle timecode', 'Beatgrid, reverse, sequences, timecode vinyl')} onClick={(e) => {
          const menu = toolMenu(d);
          menu.splice(4, 0, { label: tr('Corriger la grille rythmique', 'Edit beatgrid'), checked: grid, run: () => setGrid(!grid) });
          menuUnder(e.currentTarget, menu);
        }}><Ellipsis size={14} /></Btn>
      </div>
      {grid && <GridTools d={d} />}
    </>
  );
}

/** Aides de jeu : calage au temps, slip, tonalité. */
function Toggles({ d }: { d: number }) {
  const [q, slip, lock, semis] = [useDeck(d, (s) => s.quantize), useDeck(d, (s) => s.slip), useDeck(d, (s) => s.keylock), useDeck(d, (s) => Math.round(s.keyShift))];
  return (
    <div className="foot-tools">
      <Btn small className="square" on={q} aria-label="Quantize" press={() => deck(d, { t: 'setQuantize', on: !q })} title={tr('Quantize : tout tombe sur le temps', 'Quantize: everything lands on the beat')}><Magnet size={13} /></Btn>
      <Btn small className="slip" on={slip} press={() => deck(d, { t: 'setSlip', on: !slip })} title={tr('Slip : la lecture continue dessous pendant boucles et scratchs', 'Slip: playback carries on underneath loops and scratches')}>Slip</Btn>
      <span className="group">
        <Btn small className="square" on={lock} onClick={() => deck(d, { t: 'setKeylock', on: !lock })} title={tr('Garder la tonalité quand le tempo change', 'Keep the key when tempo changes')} aria-label={tr('Verrouiller la tonalité', 'Key lock')}>{lock ? <Lock size={12} /> : <LockOpen size={12} />}</Btn>
        <span className="stepper" role="group" aria-label={tr('Transposer', 'Transpose')}>
          <button type="button" aria-label={tr('Un demi-ton plus bas', 'Down a semitone')} onClick={() => deck(d, { t: 'setKeyShift', semitones: clamp(semis - 1, -12, 12) })}><Minus size={11} /></button>
          <b>{semis > 0 ? `+${num(semis)}` : num(semis)}</b>
          <button type="button" aria-label={tr('Un demi-ton plus haut', 'Up a semitone')} onClick={() => deck(d, { t: 'setKeyShift', semitones: clamp(semis + 1, -12, 12) })}><Plus size={11} /></button>
        </span>
        <Btn small className="match" action={`deck${d + 1}.matchKey`} title={tr('Accorder la tonalité avec l’autre deck', 'Match the key of the other deck')} onClick={() => matchKey(d)}>{tr('Accord', 'Match')}</Btn>
      </span>
    </div>
  );
}

interface Pad {
  label: string;
  sub?: string;
  color?: string;
  on?: boolean;
  down: () => void;
  up?: () => void;
  menu?: () => MenuItem[];
  empty?: boolean;
  /** Attend le prochain cran de la grille pour partir. */
  wait?: boolean;
  /** Allumé au repos, éteint quand on le coupe : les stems. */
  off?: boolean;
}

function usePads(d: number, mode: PadMode): Pad[] {
  const info = useApp((a) => a.decks[d]);
  const hot = useDeck(d, (s) => s.hotcues);
  const [loopIn, loopOut, loopOn] = [useDeck(d, (s) => s.loopIn), useDeck(d, (s) => s.loopOut), useDeck(d, (s) => s.loopActive)];
  const slice = useDeck(d, (s) => s.slicerSlice);
  const bank = useEngine((e) => e.samplerBank);
  const ringing = useEngine((e) => e.samplerPlaying);
  const samples = useApp((a) => a.sampler[bank]);
  const cueBank = usePrefs((s) => s.cueBank[d as 0] ?? 0) * 8;
  const held = useDeck(d, (s) => s.padFx);
  const padFx = useApp((a) => a.mirror.padFx);
  const listen = useDeck(d, (s) => s.stemListen);
  const slipOn = useDeck(d, (s) => s.slip);
  const loopLen = usePrefs((s) => s.loopBeats);
  const [mutes, loaded, rev] = [useDeck(d, (s) => s.stemMutes), useDeck(d, (s) => s.stemsLoaded), useDeck(d, (s) => s.reverse)];
  const cue = (kind: 'hot' | 'loop', i: number) => info?.cues.find((c) => c.kind === kind && c.idx === i);
  const beatLen = loopIn !== null && loopOut !== null ? ((loopOut - loopIn) * (info?.track?.bpm ?? 0)) / 60 : 0;
  const color = async (kind: 'hot' | 'loop', index: number, now: string) => {
    const c = await askColor(tr('Couleur du repère', 'Cue colour'), now);
    if (c) await run({ op: 'cueEdit', deck: d, kind, index, name: null, color: c });
  };
  const rename = async (kind: 'hot' | 'loop', index: number, now: string) => {
    const name = await prompt(tr('Nom du repère', 'Cue name'), now);
    if (name !== null) await run({ op: 'cueEdit', deck: d, kind, index, name, color: null });
  };
  switch (mode) {
    case 'cue':
      return hot.slice(cueBank, cueBank + 8).map((h, k) => {
        const i = cueBank + k;
        const c = cue('hot', i);
        const col = cueColor(c?.color, i);
        return {
          label: h ? c?.name || (h.loopSec > 0 ? tr('Boucle', 'Loop') : `Cue ${i + 1}`) : String(i + 1), sub: h ? time(h.sec) : undefined, color: h ? col : undefined, empty: !h,
          down: () => hotcue(d, i, true), up: () => hotcue(d, i, false),
          menu: () => h ? [
            { label: tr('Renommer…', 'Rename…'), run: () => void rename('hot', i, c?.name ?? '') },
            { label: tr('Couleur…', 'Colour…'), run: () => void color('hot', i, col) },
            { label: tr('Replacer ici', 'Move here'), run: () => deck(d, { t: 'hotcueSet', index: i }) },
            { label: tr('Supprimer', 'Delete'), danger: true, run: () => deck(d, { t: 'hotcueClear', index: i }) },
          ] : [{ label: tr('Placer ici', 'Set here'), run: () => deck(d, { t: 'hotcueSet', index: i }) }],
        };
      });
    case 'loops':
      return Array.from({ length: 8 }, (_, i) => {
        const c = cue('loop', i);
        const on = !!c && loopOn && loopIn !== null && Math.abs(loopIn - c.sec) < 0.01;
        return {
          label: c ? c.name || tr(`Boucle ${i + 1}`, `Loop ${i + 1}`) : String(i + 1), sub: c ? time(c.sec) : loopIn !== null ? tr('enregistrer', 'save') : undefined,
          color: c ? cueColor(c.color, i) : undefined, on, empty: !c,
          down: () => void run(c ? { op: 'loopRecall', deck: d, index: i } : { op: 'loopSave', deck: d, index: i }),
          menu: () => c ? [
            { label: tr('Renommer…', 'Rename…'), run: () => void rename('loop', i, c.name) },
            { label: tr('Couleur…', 'Colour…'), run: () => void color('loop', i, cueColor(c.color, i)) },
            { label: tr('Remplacer par la boucle en cours', 'Replace with current loop'), run: () => void run({ op: 'loopSave', deck: d, index: i }) },
            { label: tr('Supprimer', 'Delete'), danger: true, run: () => void run({ op: 'loopDelete', deck: d, index: i }) },
          ] : [],
        };
      });
    case 'auto':
      return AUTO.map((b) => ({ label: beatText(b), sub: tr('temps', 'beats'), on: loopOn && Math.abs(beatLen - b) < b * 0.05, down: () => deck(d, { t: 'autoLoop', beats: b }) }));
    case 'roll':
      return [
        ...ROLLS.map((b): Pad => ({ label: beatText(b), sub: 'roll', down: () => deck(d, { t: 'rollBegin', beats: b }), up: () => deck(d, { t: 'rollEnd' }) })),
        { label: tr('Censure', 'Censor'), sub: tr('tenir', 'hold'), down: () => deck(d, { t: 'censorBegin' }), up: () => deck(d, { t: 'censorEnd' }) },
        { label: tr('Inverse', 'Reverse'), sub: rev ? tr('en marche', 'on') : tr('basculer', 'toggle'), on: rev, down: () => deck(d, { t: 'setReverse', on: !rev }) },
      ];
    case 'cueloop':
      return hot.slice(cueBank, cueBank + 8).map((h, k): Pad => {
        const i = cueBank + k;
        const on = !!h && loopOn && loopIn !== null && Math.abs(loopIn - h.sec) < 0.01;
        return {
          label: h ? cue('hot', i)?.name || `Cue ${i + 1}` : String(i + 1), sub: h ? tr(`${beatText(loopLen)} temps`, `${beatText(loopLen)} beats`) : undefined, on, empty: !h,
          color: h ? cueColor(cue('hot', i)?.color, i) : undefined,
          // Un second appui rend le morceau ; un emplacement vide se remplit comme un repère.
          down: () => deck(d, on ? { t: 'loopExit' } : h ? { t: 'cueLoop', index: i, beats: loopLen } : { t: 'hotcueSet', index: i }), up: () => hotcue(d, i, false),
        };
      });
    case 'vinyl':
      return [
        ...SPINS.map((beats): Pad => ({ label: tr('Frein', 'Brake'), sub: tr(`${beats} temps`, `${beats} beats`), down: () => deck(d, { t: 'spin', back: false, beats }) })),
        { label: tr('Censure', 'Censor'), sub: tr('tenir', 'hold'), down: () => deck(d, { t: 'censorBegin' }), up: () => deck(d, { t: 'censorEnd' }) },
        ...SPINS.map((beats): Pad => ({ label: 'Backspin', sub: tr(`${beats} temps`, `${beats} beats`), down: () => deck(d, { t: 'spin', back: true, beats }) })),
        { label: 'Slip', sub: slipOn ? tr('le morceau continue', 'track keeps going') : tr('coupé', 'off'), on: slipOn, down: () => deck(d, { t: 'setSlip', on: !slipOn }) },
      ];
    case 'stems': {
      if (!loaded) return Array.from({ length: 8 }, (_, i): Pad => ({ label: i ? '' : tr('Séparer', 'Separate'), sub: i ? undefined : tr('voix, batterie…', 'vocals, drums…'), empty: true, down: () => i === 0 && info?.track && void run({ op: 'stemsStart', deck: d }) }));
      const quick = (label: string, m: number): Pad => {
        const on = (mutes & 31) === (~m & 31);
        // Un second appui remet tout : l'acapella se lance et se retire du même doigt.
        return { label, sub: on ? tr('tout remettre', 'restore all') : tr('seule', 'only'), on, down: () => toggleOnly(d, m) };
      };
      const parts = info?.stems.parts ?? 0;
      const list = [
        ...present(parts).map(({ i, name: n }): Pad => {
          const off = ((mutes >> i) & 1) === 1;
          return { label: n, sub: off ? tr('coupé', 'muted') : tr('actif', 'on'), color: STEM_COLORS[i], off, down: () => deck(d, { t: 'stemMute', stem: i, on: !off }) };
        }),
        { label: 'A / B', sub: [tr('comparer', 'compare'), 'original', tr('somme', 'sum')][listen], on: listen > 0, down: () => nextListen(d) },
        quick('Acapella', VOCALS), quick('Instrumental', INSTRUMENTAL),
        ...(parts & DRUMS ? [quick(tr('Batterie', 'Drums'), DRUMS)] : []),
      ];
      return Array.from({ length: 8 }, (_, i): Pad => list[i] ?? { label: '', empty: true, down: () => undefined });
    }
    case 'padfx':
      return padFx.map((s, i): Pad => ({
        label: nameOf(s), sub: tr('tenir', 'hold'), on: ((held >> i) & 1) === 1,
        down: () => fx({ t: 'pad', deck: d, index: i, on: true }), up: () => fx({ t: 'pad', deck: d, index: i, on: false }),
        menu: () => presetMenu([], (setup) => fx({ t: 'padSetup', index: i, setup }), s, () => undefined),
      }));
    case 'slicer':
      return Array.from({ length: 8 }, (_, i) => ({ label: String(i + 1), sub: tr('tranche', 'slice'), on: slice === i, down: () => deck(d, { t: 'slicerPress', index: i }), up: () => deck(d, { t: 'slicerRelease' }) }));
    case 'jump':
      return JUMPS.map((b) => ({ label: b > 0 ? `+${b}` : String(b), sub: tr('temps', 'beats'), down: () => deck(d, { t: 'beatJump', beats: b }) }));
    case 'pitch': {
      const i = Math.max(0, hot.findIndex(Boolean));
      return [-4, -3, -2, -1, 0, 1, 2, 3].map((n) => ({
        label: n > 0 ? `+${n}` : String(n), sub: `Cue ${i + 1}`, empty: !hot[i], down: () => deck(d, { t: 'pitchPlay', index: i, semitones: n }),
      }));
    }
    case 'sampler':
      return Array.from({ length: 8 }, (_, i) => {
        const s = samples?.[i];
        return {
          label: s?.name ?? String(i + 1), color: s ? cueColor(s.color, i) : undefined, on: ((ringing >> i) & 1) === 1, wait: ((ringing >> (16 + i)) & 1) === 1, empty: !s,
          down: () => sampler({ t: 'press', slot: i }), up: () => sampler({ t: 'release', slot: i }),
          menu: () => [{ label: tr('Capturer la boucle du deck ici', 'Capture deck loop here'), run: () => void run({ op: 'samplerCapture', deck: d, bank, slot: i }) }],
        };
      });
  }
}

export function Pads({ d, big, pro }: { d: number; big?: boolean; pro?: boolean }) {
  const modes = usePrefs((s) => s.padMode);
  const banks = usePrefs((s) => s.cueBank);
  const mode = modes[d as 0];
  const bank = banks[d as 0] ?? 0;
  const four = usePrefs((s) => s.fourPads) && !big;
  // Sur une rangée, les seize repères se parcourent quatre par quatre.
  const [page, setPage] = useState(0);
  const from = !four ? 0 : mode === 'cue' || mode === 'cueloop' ? page * 4 : (FOUR[mode] ?? 0);
  const pads = usePads(d, mode).slice(from, four ? from + 4 : undefined);
  const all = PAD_MODES();
  // Les onglets qui ne tiennent pas partent, du dernier au premier : le menu « Plus » les contient tous.
  const fit = useFit(6);
  const set = (v: PadMode) => {
    const n: typeof modes = [...modes];
    n[d as 0] = v;
    setPrefs({ padMode: n });
    if (v === 'slicer') deck(d, { t: 'setSlicer', domainBeats: 8, sliceBeats: 1 });
  };
  // La vue Pads montre déjà le sampler en dessous.
  const shown = big ? all.filter((m) => m.v !== 'sampler' || m.v === mode) : (pro ? PRO_MODES : MAIN_MODES).flatMap((v) => all.filter((m) => m.v === v));
  const other = shown.some((m) => m.v === mode) ? undefined : all.find((m) => m.v === mode);
  return (
    <div className={cx('pads-box', big && 'big', four && 'one')}>
      <div className="pad-modes" role="tablist" aria-label={tr('Mode des pads', 'Pad mode')} ref={big ? undefined : fit}>
        {shown.map((m, i) => <button type="button" key={m.v} role="tab" data-rank={shown.length - i} aria-selected={m.v === mode} className={cx(m.v === mode && 'on')} onClick={() => set(m.v)}>{m.label}</button>)}
        {!big && <button type="button" className={cx(other && 'on')} aria-haspopup="menu" onClick={(e) => menuUnder(e.currentTarget, [
          ...all.map((m): MenuItem => ({ label: m.label, checked: m.v === mode, run: () => set(m.v) })), { sep: true, label: '' },
          { label: tr('Une seule rangée de pads', 'Single row of pads'), checked: four, run: () => setPrefs({ fourPads: !four }) },
        ])}>{other?.label ?? tr('Plus', 'More')} <ChevronDown size={11} /></button>}
        <span className="grow" />
        {(mode === 'cue' || mode === 'cueloop') && pro && !four && (
          <button type="button" className="bank" aria-label={tr('Rangée de repères', 'Cue bank')} title={tr('Repères 1 à 8 ou 9 à 16', 'Cues 1 to 8 or 9 to 16')} onClick={() => {
            const n: typeof banks = [...banks];
            n[d as 0] = 1 - bank;
            setPrefs({ cueBank: n });
          }}>{bank ? '9-16' : '1-8'}</button>
        )}
        {(mode === 'cue' || mode === 'cueloop') && !(pro && !four) && (
          <Seg<number> label={tr('Rangée de repères', 'Cue bank')} value={four ? bank * 2 + page : bank} options={(four ? ['1-4', '5-8', '9-12', '13-16'] : ['1-8', '9-16']).map((label, v) => ({ v, label }))} onChange={(v) => {
            const n: typeof banks = [...banks];
            n[d as 0] = four ? v >> 1 : v;
            setPage(four ? v & 1 : 0);
            setPrefs({ cueBank: n });
          }} />
        )}
      </div>
      <div className="pads">
        {pads.map((p, i) => (
          <Hold
            key={`${mode}${from + i}`} className={cx('pad', p.empty && 'empty', p.off && 'off', p.wait && 'wait')} on={p.on} action={mode === 'cue' && !big ? `deck${d + 1}.cue${bank * 8 + from + i + 1}` : undefined}
            style={p.color ? ({ '--pad': p.color } as React.CSSProperties) : undefined} data-filled={p.color ? '' : undefined}
            onDown={p.down} onUp={p.up ?? (() => undefined)} onContextMenu={(e) => p.menu && openMenu(e, p.menu())}
            aria-label={`Pad ${from + i + 1} ${p.label}`}
          >
            <b>{p.label}</b>
            {p.sub && <small>{p.sub}</small>}
          </Hold>
        ))}
      </div>
    </div>
  );
}

/** Fader de tempo ; dans l'écran « 2-Deck Pro », SYNC est au-dessus et l'écart en direct entre les deux boutons. */
export function Tempo({ d, pro }: { d: number; pro?: boolean }) {
  const tempo = useDeck(d, (s) => s.tempo);
  const sync = useDeck(d, (s) => s.sync);
  const ranges = useSettings((s) => s.decks.pitchRange);
  const range = ranges[d as 0];
  const v = clamp((tempo - 1) * 100, -range, range);
  return (
    <div className="tempo">
      {pro && <SyncBtn d={d} />}
      <button type="button" className="range" title={tr('Course du tempo', 'Tempo range')} onClick={(e) => menuUnder(e.currentTarget, [4, 6, 8, 10, 16, 25, 50, 100].map((r) => ({
        label: `± ${r} %`, checked: r === range,
        run: () => {
          const n: typeof ranges = [...ranges];
          n[d as 0] = r;
          void patchSettings({ decks: { pitchRange: n } });
        },
      })))}>±{num(range)}</button>
      <Fader
        invert value={v} min={-range} max={range} reset={0} ticks={10} label={tr('Tempo', 'Tempo')} format={(x) => `${x > 0 ? '+' : ''}${num(x, 2)} %`}
        onChange={(x) => {
          // Toucher le tempo reprend la main sur la synchronisation, comme sur une platine.
          if (sync) deck(d, { t: 'setSync', mode: 'off' });
          deck(d, { t: 'setTempo', value: x / 100 });
        }}
      />
      <div className="bend">
        <Hold small action={`deck${d + 1}.bendDown`} aria-label={tr('Ralentir', 'Bend down')} onDown={() => deck(d, { t: 'bend', value: -0.04 })} onUp={() => deck(d, { t: 'bend', value: 0 })}>−</Hold>
        {pro && <button type="button" className="live-pct" title={tr('Revenir au tempo d’origine', 'Back to the original tempo')} onClick={() => {
          if (sync) deck(d, { t: 'setSync', mode: 'off' });
          deck(d, { t: 'setTempo', value: 0 });
        }}>{tempo > 1 ? '+' : ''}{num((tempo - 1) * 100, 1)}%</button>}
        <Hold small action={`deck${d + 1}.bendUp`} aria-label={tr('Accélérer', 'Bend up')} onDown={() => deck(d, { t: 'bend', value: 0.04 })} onUp={() => deck(d, { t: 'bend', value: 0 })}>+</Hold>
      </div>
    </div>
  );
}

export function StemStrip({ d }: { d: number }) {
  const st = useApp((a) => a.decks[d]?.stems);
  const loaded = useDeck(d, (s) => s.stemsLoaded);
  const mutes = useDeck(d, (s) => s.stemMutes);
  const has = useApp((a) => !!a.decks[d]?.track);
  if (!loaded) {
    return (
      <div className="stem-strip">
        <Btn small disabled={!has || st?.state === 'working'} onClick={() => void run({ op: 'stemsStart', deck: d })}>
          <AudioLines size={13} /> {st?.state === 'working' ? `${tr('Séparation', 'Separating')} ${percent(st.progress)}` : tr('Séparer voix et instruments', 'Separate vocals and instruments')}
        </Btn>
        {st?.state === 'missing' && <StemEngine onlyMissing />}
      </div>
    );
  }
  return (
    <div className="stem-strip" role="group" aria-label="Stems" title={st && deckLabel(st)}>
      {present(st?.parts ?? 0).map(({ i, name: n }) => {
        const off = ((mutes >> i) & 1) === 1;
        return (
          <button type="button" key={n} aria-pressed={!off} className={cx('stem-key', off && 'off')} style={{ '--stem': STEM_COLORS[i] } as React.CSSProperties} onClick={() => deck(d, { t: 'stemMute', stem: i, on: !off })}>{n}</button>
        );
      })}
      {st && <small className="stem-tag">{st.ai ? st.backend : tr('sans IA', 'no AI')}</small>}
    </div>
  );
}

/** Transport complet d'un deck, pour les vues qui n'affichent pas tout le panneau. */
export function DeckFoot({ d }: { d: number }) {
  return (
    <footer className="deck-foot">
      <Transport d={d} />
      <DeckClock d={d} />
      <Cue d={d} />
    </footer>
  );
}

export function Cue({ d }: { d: number }) {
  const pfl = useDeck(d, (s) => s.pfl);
  return <Btn on={pfl} className="pfl solid" title={tr('Écouter au casque', 'Headphone cue')} aria-label={tr('Écouter au casque', 'Headphone cue')} action={`deck${d + 1}.pfl`} onClick={() => deck(d, { t: 'cue', on: !pfl })}><Headphones size={15} /></Btn>;
}

/** Tout panneau lié à un deck accepte les morceaux de la bibliothèque. */
export const useDeckDrop = (d: number) => useDrop<HTMLElement>((p) => p.kind === 'tracks', (p) => p.kind === 'tracks' && p.ids[0] !== undefined && void load(d, p.ids[0]));

export function DeckPanel({ d, compact }: { d: number; compact?: boolean }) {
  const style = useDeckStyle(d);
  const platter = usePrefs((s) => s.platter);
  const drop = useDeckDrop(d);
  return (
    <section
      ref={drop} className={cx('deck', compact && 'compact', d % 2 === 1 && 'mirror', (compact || !platter) && 'flat')} style={style} aria-label={`Deck ${d + 1}`} data-files={`deck:${d}`}
      onPointerDownCapture={() => useStore.getState().focusDeck !== d && useStore.setState({ focusDeck: d })}
    >
      <Header d={d} />
      <Overview d={d} />
      <div className="deck-body">
        {!compact && platter && <Platter d={d} />}
        <div className="deck-main">
          <Tools d={d} />
          <Pads d={d} />
          {!compact && <StemStrip d={d} />}
        </div>
        <Tempo d={d} />
      </div>
      <footer className="deck-foot">
        <Transport d={d} />
        <Toggles d={d} />
      </footer>
    </section>
  );
}

/** Deck réduit à une ligne, quand la bibliothèque prend toute la place. */
export function MiniDeck({ d }: { d: number }) {
  const style = useDeckStyle(d);
  const drop = useDeckDrop(d);
  const live = useDeck(d, (s) => s.bpm);
  const semis = useDeck(d, (s) => Math.round(s.keyShift));
  const t = useApp((a) => a.decks[d]?.track);
  return (
    <section ref={drop} className="mini" style={style} aria-label={`Deck ${d + 1}`} data-files={`deck:${d}`}>
      <b className="deck-no">{d + 1}</b>
      <DeckTitle d={d} />
      <Overview d={d} />
      <DeckClock d={d} />
      <b>{t ? bpm(live || t.bpm) || '--' : '--'}</b>
      <KeyChip camelot={t?.camelot ?? null} semis={semis} />
      <Transport d={d} />
      <Cue d={d} />
    </section>
  );
}

export function DeckClock({ d }: { d: number }) {
  const ref = useRef<HTMLSpanElement>(null);
  const remain = usePrefs((s) => s.remain);
  const has = useApp((a) => !!a.decks[d]?.track);
  useFrame(() => {
    const el = ref.current;
    if (!el) return;
    const s = deckOf(engineState(), d);
    const left = s.duration - headOf(d);
    const t = has ? (remain ? `-${time(Math.max(0, left), true)}` : time(headOf(d), true)) : '--:--';
    if (el.textContent !== t) el.textContent = t;
    const end = has ? (engineState().guide[d]?.ending ?? 0) : 0;
    if (end) el.dataset.end = String(end);
    else delete el.dataset.end;
  });
  return <button type="button" className="clock" onClick={() => setPrefs({ remain: !remain })} title={remain ? tr('Temps restant', 'Time remaining') : tr('Temps écoulé', 'Time elapsed')}><span ref={ref}>--:--</span></button>;
}
