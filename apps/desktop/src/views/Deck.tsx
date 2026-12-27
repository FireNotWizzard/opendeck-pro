import { Disc3, Ellipsis, Headphones, Lock, Minus, Pause, Play, Plus, Waves as WavesIcon } from 'lucide-react';
import { memo, useEffect, useRef, useState } from 'react';
import { hotcue, toggleLoop } from '../lib/actions';
import { keyColor, musical, name as camName, parse, shift } from '../lib/camelot';
import { useDrop } from '../lib/drag';
import { deck, deckOf, engineState, headOf, sampler, useDeck, useEngine } from '../lib/engine';
import { beats as beatText, bpm, clamp, percent, time } from '../lib/format';
import { useCanvasSize, useFrame } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { askColor, menuUnder, openMenu, prompt, type MenuItem } from '../lib/overlay';
import { prefs, setPrefs, usePrefs, type PadMode } from '../lib/prefs';
import { useCover } from '../lib/cover';
import { load, patchSettings, run, useApp, useSettings, useStore } from '../lib/store';
import { SECTION_COLORS, STEM_COLORS, cueColor, useDeckPaint, useDeckStyle } from '../lib/theme';
import { drawOverview } from '../lib/waveform';
import { Btn, Fader, Hold, cx } from '../ui/controls';
import { GridTools, useWave } from './Waves';

export const PAD_MODES = (): { v: PadMode; label: string }[] => [
  { v: 'cue', label: 'Cues' },
  { v: 'loops', label: tr('Boucles', 'Loops') },
  { v: 'auto', label: 'Auto' },
  { v: 'roll', label: 'Roll' },
  { v: 'slicer', label: 'Slicer' },
  { v: 'jump', label: tr('Sauts', 'Jumps') },
  { v: 'pitch', label: 'Pitch' },
  { v: 'sampler', label: 'Sampler' },
];
const AUTO = [0.125, 0.25, 0.5, 1, 2, 4, 8, 16];
const ROLLS = [1 / 32, 1 / 16, 0.125, 0.25, 0.5, 1, 2, 4];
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
  const redraw = () => back.current && drawOverview(back.current, w, paint, 1.6 * (info?.track?.autoGain ?? 1));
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
    const total = s.duration || dur;
    if (!info?.track || total <= 0) return;
    const r = c.width / Math.max(1, c.clientWidth);
    const x = (t: number) => (t / total) * c.width;
    const h = c.height;
    for (const k of info.sections) {
      g.fillStyle = SECTION_COLORS[k.kind];
      g.fillRect(x(k.start), h - 3 * r, Math.max(1, x(k.end) - x(k.start) - r), 3 * r);
    }
    const pos = x(headOf(d));
    g.fillStyle = day ? 'rgba(240,240,236,.62)' : 'rgba(12,13,15,.62)';
    g.fillRect(0, 0, pos, h - 3 * r);
    if (s.loopIn !== null && s.loopOut !== null) {
      g.fillStyle = s.loopActive ? prefs().colors[d as 0] : 'rgba(140,146,154,.6)';
      g.globalAlpha = 0.45;
      g.fillRect(x(s.loopIn), 0, Math.max(2 * r, x(s.loopOut) - x(s.loopIn)), h);
      g.globalAlpha = 1;
    }
    s.hotcues.forEach((q, i) => {
      if (!q) return;
      g.fillStyle = cueColor(info.cues.find((y) => y.kind === 'hot' && y.idx === i)?.color, i);
      g.fillRect(x(q.sec) - r, 0, 2 * r, h);
      g.beginPath();
      g.moveTo(x(q.sec) - 4 * r, 0);
      g.lineTo(x(q.sec) + 4 * r, 0);
      g.lineTo(x(q.sec), 5 * r);
      g.fill();
    });
    g.fillStyle = day ? '#101215' : '#fff';
    g.fillRect(pos - r, 0, 2 * r, h);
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

/** Plateau : tourne à 33 tours, se scratche à la souris, montre la progression et le temps restant. */
const TURN = 60 / (100 / 3);
function Platter({ d }: { d: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const ring = useRef<SVGCircleElement>(null);
  const label = useRef<HTMLSpanElement>(null);
  const track = useApp((a) => a.decks[d]?.track ?? null);
  const cover = useCover(track?.id ?? null);
  const remain = usePrefs((s) => s.remain);
  const hand = useRef<{ a: number; t: number } | null>(null);
  useFrame(() => {
    const s = deckOf(engineState(), d);
    const p = headOf(d);
    ref.current?.style.setProperty('--turn', `${(((p / TURN) % 1) * 360).toFixed(2)}deg`);
    const left = s.duration - p;
    ring.current?.setAttribute('stroke-dashoffset', String(s.duration > 0 ? 301.6 * (1 - clamp(p / s.duration, 0, 1)) : 301.6));
    if (label.current) {
      const t = track ? (remain ? `-${time(Math.max(0, left), true)}` : time(p, true)) : '--:--';
      if (label.current.textContent !== t) label.current.textContent = t;
      label.current.toggleAttribute('data-end', s.playing && left < 30 && left > 0);
    }
  });
  const angle = (e: React.PointerEvent) => {
    const r = e.currentTarget.getBoundingClientRect();
    return Math.atan2(e.clientY - r.top - r.height / 2, e.clientX - r.left - r.width / 2);
  };
  const end = () => {
    if (hand.current) deck(d, { t: 'scratchEnd' });
    hand.current = null;
  };
  return (
    <div className="platter-box">
      <div
        ref={ref} className="platter" role="img" aria-label={tr('Plateau, à faire tourner pour scratcher', 'Platter, spin to scratch')}
        onPointerDown={(e) => {
          if (e.button !== 0 || !track) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          hand.current = { a: angle(e), t: e.timeStamp };
          deck(d, { t: 'scratchBegin' });
        }}
        onPointerMove={(e) => {
          const h = hand.current;
          if (!h) return;
          const a = angle(e);
          let da = a - h.a;
          if (da > Math.PI) da -= Math.PI * 2;
          if (da < -Math.PI) da += Math.PI * 2;
          h.a = a;
          deck(d, { t: 'scratchMove', sec: (da / (Math.PI * 2)) * TURN });
        }}
        onPointerUp={end} onPointerCancel={end}
      >
        <svg viewBox="0 0 100 100" aria-hidden>
          <circle className="ring-bg" cx="50" cy="50" r="48" />
          <circle ref={ring} className="ring" cx="50" cy="50" r="48" strokeDasharray="301.6" strokeDashoffset="301.6" transform="rotate(-90 50 50)" />
        </svg>
        <div className="disc">
          <div className="disc-art" style={cover ? { backgroundImage: `url(${cover})` } : undefined}>{!cover && <Disc3 size={26} strokeWidth={1.2} />}</div>
          <i />
        </div>
      </div>
      <button type="button" className="clock" onClick={() => setPrefs({ remain: !remain })} title={remain ? tr('Temps restant', 'Time remaining') : tr('Temps écoulé', 'Time elapsed')}>
        <span ref={label}>--:--</span>
      </button>
    </div>
  );
}

function Header({ d }: { d: number }) {
  const info = useApp((a) => a.decks[d]);
  const live = useDeck(d, (s) => s.bpm);
  const tempo = useDeck(d, (s) => s.tempo);
  const semis = useDeck(d, (s) => s.keyShift);
  const leader = useDeck(d, (s) => s.leader);
  const t = info?.track;
  const st = info?.stems;
  const menu = (): MenuItem[] => [
    { label: tr('Éjecter', 'Eject'), run: () => void run({ op: 'eject', deck: d }) },
    { label: tr('Analyser de nouveau', 'Analyze again'), run: () => t && void run({ op: 'analyze', ids: [t.id], unlock: true }) },
    { label: tr('Séparer les stems', 'Separate stems'), run: () => void run({ op: 'stemsStart', deck: d }) },
    { sep: true, label: '' },
    ...([['setCuePoint', tr('Placer le CUE ici', 'Set CUE here')]] as const).map(([k, l]) => ({ label: l, run: () => deck(d, { t: k, sec: headOf(d) }) })),
    { label: tr('Piloter le tempo général', 'Lead the master tempo'), checked: leader, run: () => deck(d, { t: 'setLeader' }) },
    { sep: true, label: '' },
    { label: tr('Suggestions pour enchaîner', 'Suggest next track'), run: () => {
      useStore.setState({ focusDeck: d });
      setPrefs({ dock: 'assistant' });
    } },
  ];
  return (
    <header className="deck-head">
      <button type="button" className="deck-no" onClick={(e) => menuUnder(e.currentTarget, menu())} aria-label={tr(`Menu du deck ${d + 1}`, `Deck ${d + 1} menu`)}>
        {d + 1}
      </button>
      <div className="deck-title">
        <strong title={t?.title}>{t ? t.title : info?.decoding ? tr('Chargement', 'Loading') : tr('Aucun morceau', 'No track')}</strong>
        <span title={t?.artist}>{t?.artist || (t ? tr('Artiste inconnu', 'Unknown artist') : tr('Glissez-en un depuis la bibliothèque', 'Drag one from the library'))}</span>
      </div>
      {st && st.state === 'working' && <span className="chip" title={st.model}>Stems {percent(st.progress)}</span>}
      {st && st.state === 'ready' && <span className="chip on" title={`${st.model} · ${st.backend}`}>Stems</span>}
      {st && st.state === 'failed' && <span className="chip bad" title={st.message ?? ''}>Stems</span>}
      <div className="deck-num">
        <b data-testid={`bpm-${d}`}>{t ? bpm(live || t.bpm, 2) || '--' : '--'}</b>
        <span>{t && Math.abs(tempo - 1) > 1e-4 ? `${tempo > 1 ? '+' : ''}${num((tempo - 1) * 100, 1)} %` : 'BPM'}</span>
      </div>
      <div className="deck-num">
        <KeyChip camelot={t?.camelot ?? null} semis={Math.round(semis)} />
        <span>{semis ? `${semis > 0 ? '+' : ''}${num(semis, 0)} ${tr('ton/2', 'st')}` : tr('Tonalité', 'Key')}</span>
      </div>
    </header>
  );
}

function Transport({ d }: { d: number }) {
  const playing = useDeck(d, (s) => s.playing);
  const sync = useDeck(d, (s) => s.sync);
  const id = `deck${d + 1}`;
  // Le voyant de lecture clignote quand le morceau est chargé et à l'arrêt, comme sur une platine.
  const ready = useApp((a) => !!a.decks[d]?.track);
  return (
    <div className="transport">
      <Hold className="cue-btn" action={`${id}.cue`} title={tr('Maintenir pour écouter depuis le CUE', 'Hold to play from CUE')} onDown={() => deck(d, { t: 'cueDown' })} onUp={() => deck(d, { t: 'cueUp' })}>CUE</Hold>
      <Btn className={cx('play-btn', ready && !playing && 'ready')} on={playing} action={`${id}.play`} aria-label={playing ? tr('Pause', 'Pause') : tr('Lecture', 'Play')} onClick={() => deck(d, { t: 'togglePlay' })}>
        {playing ? <Pause size={20} fill="currentColor" /> : <Play size={20} fill="currentColor" />}
      </Btn>
      <Btn
        className="sync-btn" on={sync > 0} action={`${id}.sync`} title={sync === 1 ? tr('Sync tempo', 'Tempo sync') : tr('Sync tempo et phase. Clic droit : choisir le mode', 'Tempo and phase sync. Right click: mode')}
        onClick={() => deck(d, { t: 'setSync', mode: sync ? 'off' : 'smart' })}
        onContextMenu={(e) => openMenu(e, [
          { label: tr('Sans sync', 'No sync'), checked: sync === 0, run: () => deck(d, { t: 'setSync', mode: 'off' }) },
          { label: tr('Tempo seul', 'Tempo only'), checked: sync === 1, run: () => deck(d, { t: 'setSync', mode: 'simple' }) },
          { label: tr('Tempo, phase et mesure', 'Tempo, phase and bar'), checked: sync === 2, run: () => deck(d, { t: 'setSync', mode: 'smart' }) },
        ])}
      >{sync === 1 ? 'TEMPO' : 'SYNC'}</Btn>
    </div>
  );
}

function Stepper({ value, set, label }: { value: number; set: (v: number) => void; label: string }) {
  const i = STEPS.reduce((b, x, k) => (Math.abs(x - value) < Math.abs((STEPS[b] ?? 1) - value) ? k : b), 0);
  return (
    <span className="stepper" role="group" aria-label={label}>
      <button type="button" aria-label={tr('Diviser', 'Halve')} disabled={i === 0} onClick={() => set(STEPS[i - 1] ?? value)}><Minus size={11} /></button>
      <b>{beatText(value)}</b>
      <button type="button" aria-label={tr('Doubler', 'Double')} disabled={i === STEPS.length - 1} onClick={() => set(STEPS[i + 1] ?? value)}><Plus size={11} /></button>
    </span>
  );
}

function Loops({ d }: { d: number }) {
  const active = useDeck(d, (s) => s.loopActive);
  const has = useDeck(d, (s) => s.loopIn !== null && s.loopOut !== null);
  const loop = usePrefs((s) => s.loopBeats);
  const jump = usePrefs((s) => s.jumpBeats);
  const id = `deck${d + 1}`;
  return (
    <div className="loops">
      <Btn small onClick={() => deck(d, { t: 'loopIn' })} title={tr('Début de boucle', 'Loop in')}>IN</Btn>
      <Btn small onClick={() => deck(d, { t: 'loopOut' })} title={tr('Fin de boucle', 'Loop out')}>OUT</Btn>
      <Btn small on={active} disabled={!has} onClick={() => deck(d, { t: 'loopToggle' })} title={tr('Reprendre ou quitter la boucle', 'Reloop or exit')}>{active ? tr('Sortir', 'Exit') : 'Reloop'}</Btn>
      <Btn small on={active} action={`${id}.loop`} onClick={() => toggleLoop(d)} title={tr('Boucle automatique', 'Auto loop')}>{tr('Boucle', 'Loop')}</Btn>
      <Stepper label={tr('Longueur de boucle, en temps', 'Loop length in beats')} value={loop} set={(v) => {
        if (active) deck(d, { t: 'loopScale', factor: v / loop });
        setPrefs({ loopBeats: v });
      }} />
      <span className="grow" />
      <Btn small action={`${id}.jumpBack`} aria-label={tr('Saut arrière', 'Jump back')} onClick={() => deck(d, { t: 'beatJump', beats: -jump })}>◂</Btn>
      <Stepper label={tr('Longueur de saut, en temps', 'Jump length in beats')} value={jump} set={(v) => setPrefs({ jumpBeats: v })} />
      <Btn small action={`${id}.jumpFwd`} aria-label={tr('Saut avant', 'Jump forward')} onClick={() => deck(d, { t: 'beatJump', beats: jump })}>▸</Btn>
    </div>
  );
}

function Toggles({ d }: { d: number }) {
  const [q, slip, rev, lock, flipRec, flipPlay, flipLen] = [
    useDeck(d, (s) => s.quantize), useDeck(d, (s) => s.slip), useDeck(d, (s) => s.reverse), useDeck(d, (s) => s.keylock),
    useDeck(d, (s) => s.flipRecording), useDeck(d, (s) => s.flipPlaying), useDeck(d, (s) => s.flipLen),
  ];
  const semis = useDeck(d, (s) => s.keyShift);
  const dvs = useDeck(d, (s) => s.dvsMode);
  const info = useApp((a) => a.decks[d]);
  const [grid, setGrid] = useState(false);
  const id = `deck${d + 1}`;
  const flipMenu = (): MenuItem[] => [
    { label: flipRec ? tr('Arrêter l’enregistrement', 'Stop recording') : tr('Enregistrer les sauts de cues', 'Record cue jumps'), run: () => deck(d, { t: 'flipRecord', on: !flipRec }) },
    { label: tr('Rejouer', 'Play'), disabled: !flipLen, checked: flipPlay, run: () => deck(d, { t: 'flipPlay', on: !flipPlay, looped: false }) },
    { label: tr('Rejouer en boucle', 'Play looped'), disabled: !flipLen, run: () => deck(d, { t: 'flipPlay', on: true, looped: true }) },
    { label: tr('Enregistrer sous…', 'Save as…'), disabled: !info?.flipReady, run: () => {
      void prompt(tr('Nom de la séquence', 'Sequence name'), `Flip ${(info?.flips.length ?? 0) + 1}`).then((name) => (name ? run({ op: 'flipSave', deck: d, name }) : null));
    } },
    { label: tr('Effacer', 'Clear'), disabled: !flipLen, run: () => deck(d, { t: 'flipClear' }) },
    ...(info?.flips.length ? [{ sep: true, label: '' }] : []),
    ...(info?.flips ?? []).map((f): MenuItem => ({
      label: f.name, hint: `${f.jumps} ${tr('sauts', 'jumps')}`,
      items: [
        { label: tr('Charger', 'Load'), run: () => void run({ op: 'flipLoad', deck: d, id: f.id }) },
        { label: tr('Supprimer', 'Delete'), danger: true, run: () => void run({ op: 'flipDelete', deck: d, id: f.id }) },
      ],
    })),
  ];
  return (
    <>
      <div className="toggles">
        <Btn small on={q} onClick={() => deck(d, { t: 'setQuantize', on: !q })} title={tr('Quantification : tout tombe sur le temps', 'Quantize: everything lands on the beat')}>Quantize</Btn>
        <Btn small on={slip} onClick={() => deck(d, { t: 'setSlip', on: !slip })} title={tr('Slip : la lecture continue dessous pendant boucles et scratchs', 'Slip: playback carries on underneath loops and scratches')}>Slip</Btn>
        <Btn small on={rev} onClick={() => deck(d, { t: 'setReverse', on: !rev })}>{tr('Inverse', 'Reverse')}</Btn>
        <Hold small action={`${id}.censor`} onDown={() => deck(d, { t: 'censorBegin' })} onUp={() => deck(d, { t: 'censorEnd' })} title={tr('Maintenir : lecture inversée puis reprise au bon endroit', 'Hold: reverse, then resume where it would have been')}>{tr('Censure', 'Censor')}</Hold>
        <span className="grow" />
        <Btn small on={lock} onClick={() => deck(d, { t: 'setKeylock', on: !lock })} title={tr('Verrouiller la tonalité', 'Key lock')} aria-label={tr('Verrouiller la tonalité', 'Key lock')}><Lock size={11} /></Btn>
        <span className="stepper" role="group" aria-label={tr('Transposer', 'Transpose')}>
          <button type="button" aria-label={tr('Un demi-ton plus bas', 'Down a semitone')} onClick={() => deck(d, { t: 'setKeyShift', semitones: clamp(semis - 1, -12, 12) })}><Minus size={11} /></button>
          <b>{semis > 0 ? `+${num(semis)}` : num(semis)}</b>
          <button type="button" aria-label={tr('Un demi-ton plus haut', 'Up a semitone')} onClick={() => deck(d, { t: 'setKeyShift', semitones: clamp(semis + 1, -12, 12) })}><Plus size={11} /></button>
        </span>
        <Btn small on={flipRec || flipPlay || grid || dvs > 0} tone={flipRec ? 'danger' : undefined} aria-label={tr('Plus d’outils', 'More tools')} title={tr('Flip, grille rythmique, vinyle timecode', 'Flip, beatgrid, timecode vinyl')} onClick={(e) => menuUnder(e.currentTarget, [
          { label: tr('Corriger la grille rythmique', 'Edit beatgrid'), checked: grid, run: () => setGrid(!grid) },
          { label: tr('Flip : séquence de hot cues', 'Flip: hot cue sequence'), checked: flipRec || flipPlay, items: flipMenu() },
          { label: tr('Vinyle timecode (DVS)', 'Timecode vinyl (DVS)'), checked: dvs > 0, items: [
            { label: tr('Interne', 'Internal'), checked: dvs === 0, run: () => deck(d, { t: 'setDvs', mode: 'internal' }) },
            { label: tr('Vinyle relatif', 'Relative vinyl'), checked: dvs === 1, run: () => deck(d, { t: 'setDvs', mode: 'relative' }) },
            { label: tr('Vinyle absolu', 'Absolute vinyl'), checked: dvs === 2, run: () => deck(d, { t: 'setDvs', mode: 'absolute' }) },
          ] },
        ])}><Ellipsis size={13} /></Btn>
      </div>
      {grid && <GridTools d={d} />}
    </>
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
}

function usePads(d: number, mode: PadMode): Pad[] {
  const info = useApp((a) => a.decks[d]);
  const hot = useDeck(d, (s) => s.hotcues);
  const [loopIn, loopOut, loopOn] = [useDeck(d, (s) => s.loopIn), useDeck(d, (s) => s.loopOut), useDeck(d, (s) => s.loopActive)];
  const slice = useDeck(d, (s) => s.slicerSlice);
  const bank = useEngine((e) => e.samplerBank);
  const ringing = useEngine((e) => e.samplerPlaying);
  const samples = useApp((a) => a.sampler[bank]);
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
      return hot.slice(0, 8).map((h, i) => {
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
      return ROLLS.map((b) => ({ label: beatText(b), sub: 'roll', down: () => deck(d, { t: 'rollBegin', beats: b }), up: () => deck(d, { t: 'rollEnd' }) }));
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
          label: s?.name ?? String(i + 1), color: s ? cueColor(s.color, i) : undefined, on: ((ringing >> i) & 1) === 1, empty: !s,
          down: () => sampler({ t: 'press', slot: i }), up: () => sampler({ t: 'release', slot: i }),
          menu: () => [{ label: tr('Capturer la boucle du deck ici', 'Capture deck loop here'), run: () => void run({ op: 'samplerCapture', deck: d, bank, slot: i }) }],
        };
      });
  }
}

export function Pads({ d, big }: { d: number; big?: boolean }) {
  const modes = usePrefs((s) => s.padMode);
  const mode = modes[d as 0];
  const pads = usePads(d, mode);
  return (
    <div className={cx('pads-box', big && 'big')}>
      <div className="pad-modes" role="tablist" aria-label={tr('Mode des pads', 'Pad mode')}>
        {PAD_MODES().map((m) => (
          <button
            type="button" key={m.v} role="tab" aria-selected={m.v === mode} className={cx(m.v === mode && 'on')}
            onClick={() => {
              const n: typeof modes = [...modes];
              n[d as 0] = m.v;
              setPrefs({ padMode: n });
              if (m.v === 'slicer') deck(d, { t: 'setSlicer', domainBeats: 8, sliceBeats: 1 });
            }}
          >{m.label}</button>
        ))}
      </div>
      <div className="pads">
        {pads.map((p, i) => (
          <Hold
            key={`${mode}${i}`} className={cx('pad', p.empty && 'empty')} on={p.on} action={mode === 'cue' && !big ? `deck${d + 1}.cue${i + 1}` : undefined}
            style={p.color ? ({ '--pad': p.color } as React.CSSProperties) : undefined} data-filled={p.color ? '' : undefined}
            onDown={p.down} onUp={p.up ?? (() => undefined)} onContextMenu={(e) => p.menu && openMenu(e, p.menu())}
            aria-label={`Pad ${i + 1} ${p.label}`}
          >
            <b>{p.label}</b>
            {p.sub && <small>{p.sub}</small>}
          </Hold>
        ))}
      </div>
    </div>
  );
}

function Tempo({ d }: { d: number }) {
  const tempo = useDeck(d, (s) => s.tempo);
  const sync = useDeck(d, (s) => s.sync);
  const ranges = useSettings((s) => s.decks.pitchRange);
  const range = ranges[d as 0];
  const v = clamp((tempo - 1) * 100, -range, range);
  return (
    <div className="tempo">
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
        <Hold small action={`deck${d + 1}.bendUp`} aria-label={tr('Accélérer', 'Bend up')} onDown={() => deck(d, { t: 'bend', value: 0.04 })} onUp={() => deck(d, { t: 'bend', value: 0 })}>+</Hold>
      </div>
    </div>
  );
}

export function StemStrip({ d }: { d: number }) {
  const st = useApp((a) => a.decks[d]?.stems);
  const loaded = useDeck(d, (s) => s.stemsLoaded);
  const mutes = useDeck(d, (s) => s.stemMutes);
  const names = [tr('Voix', 'Vocals'), tr('Batterie', 'Drums'), tr('Basse', 'Bass'), tr('Mélodie', 'Melody'), tr('Autre', 'Other')];
  const has = useApp((a) => !!a.decks[d]?.track);
  if (!loaded) {
    return (
      <div className="stem-strip">
        <Btn small disabled={!has || st?.state === 'working'} onClick={() => void run({ op: 'stemsStart', deck: d })}>
          <WavesIcon size={12} /> {st?.state === 'working' ? `${tr('Séparation', 'Separating')} ${percent(st.progress)}` : tr('Séparer voix et instruments', 'Separate vocals and instruments')}
        </Btn>
      </div>
    );
  }
  return (
    <div className="stem-strip" role="group" aria-label="Stems">
      {names.map((n, i) => {
        const off = ((mutes >> i) & 1) === 1;
        return (
          <button type="button" key={n} aria-pressed={!off} className={cx('stem-key', off && 'off')} style={{ '--stem': STEM_COLORS[i] } as React.CSSProperties} onClick={() => deck(d, { t: 'stemMute', stem: i, on: !off })}>{n}</button>
        );
      })}
    </div>
  );
}

/** Transport complet d'un deck, pour les vues qui n'affichent pas tout le panneau. */
export function DeckFoot({ d }: { d: number }) {
  const pfl = useDeck(d, (s) => s.pfl);
  return (
    <footer className="deck-foot">
      <Transport d={d} />
      <DeckClock d={d} />
      <Btn on={pfl} className="pfl" title={tr('Écouter au casque', 'Headphone cue')} aria-label={tr('Écouter au casque', 'Headphone cue')} action={`deck${d + 1}.pfl`} onClick={() => deck(d, { t: 'cue', on: !pfl })}><Headphones size={15} /></Btn>
    </footer>
  );
}

/** Tout panneau lié à un deck accepte les morceaux de la bibliothèque. */
export const useDeckDrop = (d: number) => useDrop<HTMLElement>((p) => p.kind === 'tracks', (p) => p.kind === 'tracks' && p.ids[0] !== undefined && void load(d, p.ids[0]));

export function DeckPanel({ d, compact }: { d: number; compact?: boolean }) {
  const style = useDeckStyle(d);
  const focus = useStore((s) => s.focusDeck === d);
  const drop = useDeckDrop(d);
  return (
    <section
      ref={drop} className={cx('deck', compact && 'compact', d % 2 === 1 && 'mirror', focus && 'focus')} style={style} aria-label={`Deck ${d + 1}`} data-files={`deck:${d}`}
      onPointerDownCapture={() => useStore.getState().focusDeck !== d && useStore.setState({ focusDeck: d })}
    >
      <Header d={d} />
      <Overview d={d} />
      <div className="deck-body">
        {!compact && <Platter d={d} />}
        <div className="deck-main">
          <Toggles d={d} />
          <Loops d={d} />
          <Pads d={d} />
          {!compact && <StemStrip d={d} />}
        </div>
        <Tempo d={d} />
      </div>
      <DeckFoot d={d} />
    </section>
  );
}

export function DeckClock({ d }: { d: number }) {
  const ref = useRef<HTMLSpanElement>(null);
  const remain = usePrefs((s) => s.remain);
  const has = useApp((a) => !!a.decks[d]?.track);
  useFrame(() => {
    const s = deckOf(engineState(), d);
    const t = has ? (remain ? `-${time(Math.max(0, s.duration - headOf(d)), true)}` : time(headOf(d), true)) : '--:--';
    if (ref.current && ref.current.textContent !== t) ref.current.textContent = t;
  });
  return <button type="button" className="clock" onClick={() => setPrefs({ remain: !remain })}><span ref={ref}>--:--</span></button>;
}
