// Deck de l'écran « 2-Deck Pro » : tout sur trois lignes, pour laisser la moitié de l'écran à la bibliothèque.
import { ChevronDown, ChevronsLeft, ChevronsRight, ChevronLeft, ChevronRight, Ellipsis, Minus, Music2, Plus, RotateCcw } from 'lucide-react';
import { useRef } from 'react';
import { matchKey, toggleLoop } from '../lib/actions';
import { musical, name as camName, parse, shift } from '../lib/camelot';
import { useThumb } from '../lib/cover';
import { deck, deckOf, engineState, headOf, useDeck } from '../lib/engine';
import { beats as beatText, bpm, clamp, time } from '../lib/format';
import { beatAt, placeAt } from '../lib/grid';
import { useFrame } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { menuUnder, type MenuItem } from '../lib/overlay';
import { setPrefs, usePrefs, prefs } from '../lib/prefs';
import { appState, useApp, useStore } from '../lib/store';
import { SECTION_COLORS, useDeckStyle } from '../lib/theme';
import { Btn, cx } from '../ui/controls';
import { BeatGuide } from './BeatGuide';
import { DeckClock, DeckTitle, KeyChip, Overview, Pads, PlayCue, STEPS, TURN, Tempo, deckMenu, jumpMenu, sizeLoop, toolMenu, useDeckDrop, useSpin } from './Deck';
import { SECTIONS } from './Waves';

const set = (el: Element | null, text: string) => {
  if (el && el.textContent !== text) el.textContent = text;
};

/** Temps de la mesure, position dans le morceau, et ce qui arrive ensuite. */
function Place({ d }: { d: number }) {
  const [dots, now, next] = [useRef<HTMLSpanElement>(null), useRef<HTMLElement>(null), useRef<HTMLElement>(null)];
  const info = useApp((a) => a.decks[d]);
  useFrame(() => {
    const sec = headOf(d);
    const at = info?.track ? placeAt(info.anchors, info.sections, sec) : null;
    set(now.current, at?.text ?? '-.-.-');
    dots.current?.setAttribute('data-beat', at?.text.at(-1) ?? '');
    const coming = info?.sections.find((s) => s.start > sec + 0.02);
    const [a, b] = [beatAt(info?.anchors ?? [], sec), coming && beatAt(info?.anchors ?? [], coming.start)];
    const el = next.current;
    if (!el) return;
    set(el, coming && a !== null && typeof b === 'number' ? `${num(Math.max(0, Math.ceil((b - a) / 4)))} › ${SECTIONS()[coming.kind]}` : at?.section ? SECTIONS()[at.section.kind] : '');
    el.style.setProperty('--phrase', SECTION_COLORS[(coming ?? at?.section)?.kind ?? 'outro']);
  });
  return (
    <div className="pro-place" title={tr('Phrase, mesure et temps, puis nombre de mesures avant la phrase suivante', 'Phrase, bar and beat, then bars left before the next phrase')}>
      <span ref={dots} className="beat-squares" aria-hidden><i /><i /><i /><i /></span>
      <b ref={now} data-testid={`pro-place-${d}`}>-.-.-</b>
      <small ref={next} />
    </div>
  );
}

const semitones = (d: number, n: number) => deck(d, { t: 'setKeyShift', semitones: clamp(n, -12, 12) });

/** Tonalité jouée : un demi-ton par bouton, douze dans chaque sens au menu. */
function KeyPicker({ d }: { d: number }) {
  const track = useApp((a) => a.decks[d]?.track);
  const semis = useDeck(d, (s) => Math.round(s.keyShift));
  const menu = (): MenuItem[] => {
    const own = parse(appState().decks[d]?.track?.camelot);
    const to = (n: number): MenuItem => {
      const k = own && shift(own, n);
      return { label: `${n > 0 ? '+' : ''}${num(n)}`, hint: k ? `${camName(k)} · ${musical(k)}` : undefined, checked: n === semis, run: () => semitones(d, n) };
    };
    return [
      { label: tr('Accorder avec l’autre deck', 'Match the other deck’s key'), run: () => matchKey(d) },
      { label: tr('Le Sync accorde aussi la tonalité', 'Sync also matches the key'), checked: prefs().syncKey, run: () => setPrefs({ syncKey: !prefs().syncKey }) },
      { label: tr('Garder la tonalité quand le tempo change', 'Keep the key when tempo changes'), checked: deckOf(engineState(), d).keylock, run: () => deck(d, { t: 'setKeylock', on: !deckOf(engineState(), d).keylock }) },
      { sep: true, label: '' },
      { label: tr('Plus haut', 'Higher'), items: Array.from({ length: 12 }, (_, i) => to(i + 1)) },
      { label: tr('Plus bas', 'Lower'), items: Array.from({ length: 12 }, (_, i) => to(-i - 1)) },
      { ...to(0), label: tr('Tonalité d’origine', 'Original key') },
    ];
  };
  return (
    <div className="key-pick" role="group" aria-label={tr('Tonalité', 'Key')}>
      <span>
        <button type="button" className="icon tiny" aria-label={tr('Un demi-ton plus haut', 'Up a semitone')} disabled={!track || semis >= 12} onClick={() => semitones(d, semis + 1)}><Plus size={11} /></button>
        <button type="button" className="icon tiny" aria-label={tr('Un demi-ton plus bas', 'Down a semitone')} disabled={!track || semis <= -12} onClick={() => semitones(d, semis - 1)}><Minus size={11} /></button>
      </span>
      <button type="button" className="key-now" data-testid={`key-${d}`} aria-haspopup="menu" title={tr('Choisir la tonalité', 'Choose the key')} onClick={(e) => menuUnder(e.currentTarget, menu())}>
        <KeyChip camelot={track?.camelot ?? null} semis={semis} /><ChevronDown size={12} />
        <small>{semis ? `${semis > 0 ? '+' : ''}${num(semis)}` : ' '}</small>
      </button>
    </div>
  );
}

/** Plateau compact : tempo joué, écart de tempo, et un arc qui montre le décalage avec le deck qui mène. */
function Jog({ d }: { d: number }) {
  const has = useApp((a) => !!a.decks[d]?.track);
  const [turn, arc, played, left] = [useRef<SVGGElement>(null), useRef<SVGCircleElement>(null), useRef<HTMLSpanElement>(null), useRef<HTMLSpanElement>(null)];
  const [live, tempo, playing] = [useDeck(d, (s) => s.bpm), useDeck(d, (s) => s.tempo), useDeck(d, (s) => s.playing)];
  const spin = useSpin(d, has);
  useFrame(() => {
    const s = deckOf(engineState(), d);
    const p = headOf(d);
    turn.current?.setAttribute('transform', `rotate(${(((p / TURN) % 1) * 360).toFixed(1)} 50 50)`);
    // Un demi-temps d'écart remplit un demi-tour.
    const off = s.phase === null ? 0 : clamp(s.phase, -0.5, 0.5) * 360;
    arc.current?.setAttribute('stroke-dasharray', `${Math.abs(off).toFixed(1)} 360`);
    arc.current?.setAttribute('transform', `rotate(${(off < 0 ? -90 + off : -90).toFixed(1)} 50 50)`);
    arc.current?.toggleAttribute('data-ok', Math.abs(off) < 7);
    set(played.current, has ? time(p, true) : '--:--');
    set(left.current, has ? `-${time(Math.max(0, s.duration - p), true)}` : '--:--');
  });
  return (
    <div className={cx('jog', playing && 'on')} role="img" aria-label={tr('Plateau, à faire tourner pour scratcher', 'Platter, spin to scratch')} {...spin}>
      <svg viewBox="0 0 100 100" aria-hidden>
        <circle className="jog-rim" cx="50" cy="50" r="46" />
        <circle ref={arc} className="jog-arc" cx="50" cy="50" r="41" pathLength="360" strokeDasharray="0 360" />
        <g ref={turn}><path className="jog-mark" d="M50 1.5v9" /></g>
      </svg>
      <div>
        <small>{`${tempo > 1 ? '+' : ''}${num((tempo - 1) * 100, 1)}%`}</small>
        <b>{has ? bpm(live, 2) || '--' : '--'}</b>
        <span ref={played}>--:--</span>
        <span ref={left}>--:--</span>
      </div>
    </div>
  );
}

function LoopBox({ d }: { d: number }) {
  const active = useDeck(d, (s) => s.loopActive);
  const has = useDeck(d, (s) => s.loopIn !== null && s.loopOut !== null);
  const [loop, jump] = [usePrefs((s) => s.loopBeats), usePrefs((s) => s.jumpBeats)];
  const more = useDeck(d, (s) => s.flipRecording || s.flipPlaying || s.reverse || s.dvsMode > 0);
  const at = STEPS.reduce((b, x, k) => (Math.abs(x - loop) < Math.abs((STEPS[b] ?? 1) - loop) ? k : b), 0);
  const id = `deck${d + 1}`;
  const size = (n: number) => sizeLoop(d, STEPS[clamp(at + n, 0, STEPS.length - 1)] ?? loop);
  return (
    <div className="pro-loop">
      <h4>LOOP</h4>
      <div className="trio">
        <Btn small press={() => size(-1)} aria-label={tr('Diviser', 'Halve')} disabled={at === 0}><ChevronLeft size={14} /></Btn>
        <Btn small on={active} action={`${id}.loop`} aria-label={tr('Boucle', 'Loop')} title={tr('Boucle automatique', 'Auto loop')} press={() => toggleLoop(d)}>{beatText(loop)}</Btn>
        <Btn small press={() => size(1)} aria-label={tr('Doubler', 'Double')} disabled={at === STEPS.length - 1}><ChevronRight size={14} /></Btn>
      </div>
      <div className="duo">
        <Btn small press={() => deck(d, { t: 'loopIn' })} title={tr('Début de boucle', 'Loop in')}>IN</Btn>
        <Btn small press={() => deck(d, { t: 'loopOut' })} title={tr('Fin de boucle', 'Loop out')}>OUT</Btn>
      </div>
      <div className="trio">
        <Btn small action={`${id}.jumpBack`} aria-label={tr('Saut arrière', 'Jump back')} title={tr('Saut arrière', 'Jump back')} press={() => deck(d, { t: 'beatJump', beats: -jump })}><ChevronsLeft size={14} /></Btn>
        <Btn small aria-label={tr('Longueur de saut, en temps', 'Jump length in beats')} title={tr('Longueur de saut, en temps', 'Jump length in beats')} onClick={(e) => menuUnder(e.currentTarget, jumpMenu())}>{beatText(jump)}</Btn>
        <Btn small action={`${id}.jumpFwd`} aria-label={tr('Saut avant', 'Jump forward')} title={tr('Saut avant', 'Jump forward')} press={() => deck(d, { t: 'beatJump', beats: jump })}><ChevronsRight size={14} /></Btn>
      </div>
      <div className="duo">
        <Btn small disabled={!has || active} aria-label={tr('Reprendre la boucle', 'Reloop')} title={tr('Reprendre la dernière boucle', 'Go back to the last loop')} press={() => deck(d, { t: 'loopToggle' })}><RotateCcw size={12} /></Btn>
        <Btn small on={more} aria-label={tr('Plus d’outils', 'More tools')} title={tr('Sens inverse, séquences, vinyle timecode', 'Reverse, sequences, timecode vinyl')} onClick={(e) => menuUnder(e.currentTarget, toolMenu(d))}><Ellipsis size={14} /></Btn>
      </div>
    </div>
  );
}

function Cover({ d }: { d: number }) {
  const url = useThumb(useApp((a) => a.decks[d]?.track?.id ?? null));
  return (
    <button type="button" className="pro-cover" style={url ? { backgroundImage: `url(${url})` } : undefined} aria-label={tr(`Menu du deck ${d + 1}`, `Deck ${d + 1} menu`)} aria-haspopup="menu" onClick={(e) => menuUnder(e.currentTarget, deckMenu(d))}>
      {!url && <Music2 size={22} strokeWidth={1.4} />}<b className="deck-no">{d + 1}</b>
    </button>
  );
}

export function ProDeck({ d }: { d: number }) {
  const style = useDeckStyle(d);
  const drop = useDeckDrop(d);
  const slip = useDeck(d, (s) => s.slip);
  const total = useApp((a) => a.decks[d]?.track?.duration);
  const failed = useApp((a) => (a.decks[d]?.stems.state === 'failed' ? (a.decks[d]?.stems.message ?? '') : null));
  return (
    <section
      ref={drop} className={cx('deck pro-deck', d % 2 === 1 && 'mirror')} style={style} aria-label={`Deck ${d + 1}`} data-files={`deck:${d}`}
      onPointerDownCapture={() => useStore.getState().focusDeck !== d && useStore.setState({ focusDeck: d })}
    >
      <Cover d={d} />
      <header className="pro-head">
        <DeckTitle d={d} />
        {failed !== null && <span className="chip bad" title={failed}>Stems</span>}
        <Place d={d} />
        <BeatGuide d={d} />
        <div className="pro-time"><DeckClock d={d} /><small>{total ? time(total) : ''}</small></div>
        <KeyPicker d={d} />
      </header>
      <Overview d={d} />
      <div className="pro-body">
        <Tempo d={d} pro />
        <Pads d={d} pro />
        <LoopBox d={d} />
        <div className="pro-jog">
          <button type="button" className={cx('slip', slip && 'on')} aria-pressed={slip} title={tr('Slip : la lecture continue dessous pendant boucles et scratchs', 'Slip: playback carries on underneath loops and scratches')} onPointerDown={(e) => e.button === 0 && deck(d, { t: 'setSlip', on: !slip })} onClick={(e) => e.detail === 0 && deck(d, { t: 'setSlip', on: !slip })}>SLIP</button>
          <Jog d={d} />
          <div className="transport"><PlayCue d={d} /></div>
        </div>
      </div>
    </section>
  );
}
