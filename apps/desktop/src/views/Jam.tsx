import { Keyboard, Square } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { leaderOf } from '../lib/actions';
import { jam, useEngine } from '../lib/engine';
import { db, percent } from '../lib/format';
import { tr } from '../lib/i18n';
import { keyLabel, pauseKeys } from '../lib/keys';
import { NOTE_NAMES, SCALES, noteName, notesOf, scaleName, scaleOf } from '../lib/jam';
import { setPrefs, usePrefs } from '../lib/prefs';
import { catalog, useApp } from '../lib/store';
import { useDeckStyle } from '../lib/theme';
import type { ArpMode } from '../lib/types';
import { Btn, Hold, Knob, Seg, Select, Switch, cx } from '../ui/controls';

const PADS = 16;
/** Deux rangées du clavier, dans le même ordre que les touches à l'écran. */
const CODES = ['KeyQ', 'KeyW', 'KeyE', 'KeyR', 'KeyT', 'KeyY', 'KeyU', 'KeyI', 'KeyA', 'KeyS', 'KeyD', 'KeyF', 'KeyG', 'KeyH', 'KeyJ', 'KeyK'];
/** Rangée du haut = aigus : la touche 0 de l'écran est le degré 8. */
const step = (i: number) => (i < 8 ? i + 8 : i - 8);

/** Synthé Jam : seize touches toujours justes, dans la tonalité du morceau qui joue, calées sur le tempo. */
export function JamDock() {
  const { jamFollow, jamRoot, jamScale, jamOctave, jamChords } = usePrefs();
  const m = useApp((a) => a.mirror.jam);
  const semis = useEngine((e) => e.decks.map((d) => Math.round(d.keyShift)).join());
  const playing = useEngine((e) => e.decks.map((d) => (d.playing ? (d.leader ? 2 : 1) : 0)).join());
  const decks = useApp((a) => a.decks);
  // `semis` et `playing` ne servent qu'à recalculer le meneur quand il change.
  const lead = playing || semis ? leaderOf() : -1;
  const loaded = lead >= 0 ? lead : decks.findIndex((d) => d.track?.camelot);
  const from = scaleOf(decks[loaded]?.track?.camelot, Number(semis.split(',')[loaded] ?? 0));
  const follow = jamFollow && !!from;
  const root = follow ? from.root : jamRoot;
  const scale = follow ? from.scale : SCALES[jamScale] ? jamScale : 'minor';
  const style = useDeckStyle(Math.max(0, loaded));
  const [keys, setKeys] = useState(false);
  const [held, setHeld] = useState<number[]>([]);
  // Notes envoyées par touche : si la gamme change pendant l'appui, ce sont bien celles-ci qu'on relâche.
  const sounding = useRef(new Map<number, number[]>());

  const press = (i: number) => {
    const notes = notesOf(root, scale, jamOctave, step(i), jamChords);
    sounding.current.set(i, notes);
    notes.forEach((note) => jam({ t: 'noteOn', note, velocity: 104 }));
    setHeld((h) => [...h, i]);
  };
  const release = (i: number) => {
    sounding.current.get(i)?.forEach((note) => jam({ t: 'noteOff', note }));
    sounding.current.delete(i);
    setHeld((h) => h.filter((x) => x !== i));
  };
  const act = useRef({ press, release });
  useEffect(() => {
    act.current = { press, release };
  });
  useEffect(() => () => jam({ t: 'allOff' }), []);
  useEffect(() => {
    if (!keys) return;
    pauseKeys(true);
    const down = (e: KeyboardEvent) => {
      if (e.key === 'Escape') return setKeys(false);
      const i = CODES.indexOf(e.code);
      if (i < 0 || e.repeat || e.ctrlKey || e.metaKey || (e.target as HTMLElement).closest('input:not([type=checkbox]), textarea, select')) return;
      e.preventDefault();
      act.current.press(i);
    };
    const up = (e: KeyboardEvent) => {
      const i = CODES.indexOf(e.code);
      if (i >= 0) act.current.release(i);
    };
    const all = () => [...sounding.current.keys()].forEach((i) => act.current.release(i));
    window.addEventListener('keydown', down);
    window.addEventListener('keyup', up);
    window.addEventListener('blur', all);
    return () => {
      all();
      pauseKeys(false);
      window.removeEventListener('keydown', down);
      window.removeEventListener('keyup', up);
      window.removeEventListener('blur', all);
    };
  }, [keys]);

  const arps: { v: ArpMode; label: string }[] = [
    { v: 'off', label: tr('Sans arpège', 'No arpeggio') }, { v: 'up', label: tr('Montant', 'Up') }, { v: 'down', label: tr('Descendant', 'Down') }, { v: 'upDown', label: tr('Aller-retour', 'Up and down') }, { v: 'random', label: tr('Au hasard', 'Random') },
  ];
  return (
    <div className="jam" style={style}>
      <div className="dock-side left">
        <Switch on={jamFollow} onChange={(v) => setPrefs({ jamFollow: v })} label={tr('Suivre le morceau', 'Follow the track')} hint={from ? `${NOTE_NAMES[from.root] ?? ''} ${scaleName(from.scale).toLowerCase()}` : tr('aucune tonalité connue', 'no known key')} />
        {!follow && (
          <div className="line">
            <Select<number> label={tr('Tonique', 'Root')} value={jamRoot} options={NOTE_NAMES.map((n, v) => ({ v, label: n }))} onChange={(v) => setPrefs({ jamRoot: v })} />
            <Select label={tr('Gamme', 'Scale')} value={scale} options={Object.keys(SCALES).map((v) => ({ v, label: scaleName(v) }))} onChange={(v) => setPrefs({ jamScale: v })} />
          </div>
        )}
        <div className="line">
          <Seg<number> label={tr('Octave', 'Octave')} value={jamOctave} options={[2, 3, 4, 5].map((v) => ({ v, label: v }))} onChange={(v) => setPrefs({ jamOctave: v })} />
          <Btn small on={jamChords} title={tr('Chaque touche joue un accord de trois notes', 'Each pad plays a three-note chord')} onClick={() => setPrefs({ jamChords: !jamChords })}>{tr('Accords', 'Chords')}</Btn>
        </div>
        <div className="line">
          <Btn small on={keys} title={tr('Jouer avec les deux rangées de lettres du clavier. Échap pour rendre les raccourcis', 'Play with the two letter rows of the keyboard. Esc gives shortcuts back')} onClick={(e) => {
            e.currentTarget.blur();
            setKeys(!keys);
          }}><Keyboard size={13} /> {tr('Clavier', 'Keyboard')}</Btn>
          <Btn small action="jamOff" aria-label={tr('Couper le son', 'Silence')} title={tr('Couper toutes les notes', 'Stop every note')} onClick={() => jam({ t: 'allOff' })}><Square size={11} fill="currentColor" /></Btn>
        </div>
      </div>
      <div className="jam-pads" role="group" aria-label={tr('Touches du synthé', 'Synth pads')}>
        {Array.from({ length: PADS }, (_, i) => {
          const notes = notesOf(root, scale, jamOctave, step(i), jamChords);
          const n = notes[0] ?? 0;
          return (
            <Hold key={i} className={cx('pad', n % 12 === root && 'root')} on={held.includes(i)} aria-label={tr(`Note ${noteName(n)}`, `Note ${noteName(n)}`)} onDown={() => press(i)} onUp={() => release(i)}>
              <b>{NOTE_NAMES[n % 12]}</b>
              <small>{keys ? keyLabel(CODES[i] ?? null) : jamChords ? notes.map((x) => NOTE_NAMES[x % 12]).join(' ') : Math.floor(n / 12) - 1}</small>
            </Hold>
          );
        })}
      </div>
      <div className="dock-side">
        <div className="patches" role="radiogroup" aria-label={tr('Son', 'Sound')}>{catalog().synths.map((s, index) => <Btn small key={s} role="radio" aria-checked={m.patch === index} on={m.patch === index} onClick={() => jam({ t: 'patch', index })}>{s}</Btn>)}</div>
        <div className="line">
          <Select<ArpMode> label={tr('Arpège', 'Arpeggio')} value={m.arp} options={arps} onChange={(mode) => jam({ t: 'arp', mode, beats: m.beats })} />
          <Select<number> label={tr('Vitesse, en temps', 'Rate, in beats')} value={m.beats} options={[1, 0.5, 0.25, 0.125].map((v) => ({ v, label: v === 1 ? '1' : `1/${1 / v}` }))} onChange={(beats) => jam({ t: 'arp', mode: m.arp, beats })} />
        </div>
        <div className="knobs">
          <Knob size={34} value={m.db} min={-40} max={6} reset={-6} label="Volume" format={(v) => db(v)} onChange={(v) => jam({ t: 'gain', db: v })} />
          <Knob size={34} value={m.cutoff} reset={0.5} label={tr('Filtre', 'Filter')} format={percent} onChange={(value) => jam({ t: 'cutoff', value })} />
          <Knob size={34} value={m.release} reset={0.4} label={tr('Traîne', 'Release')} format={percent} onChange={(value) => jam({ t: 'release', value })} />
          <Knob size={34} value={m.echo} reset={0.25} label={tr('Écho', 'Echo')} format={percent} onChange={(value) => jam({ t: 'echo', value })} />
        </div>
      </div>
    </div>
  );
}
