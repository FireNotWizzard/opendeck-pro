import { ArrowLeftRight, Headphones, Mic } from 'lucide-react';
import { deck, engineState, mixer, useDeck, useEngine } from '../lib/engine';
import { db, eqGain, eqKnob } from '../lib/format';
import { num, tr } from '../lib/i18n';
import { menuUnder } from '../lib/overlay';
import { setPrefs, usePrefs } from '../lib/prefs';
import { patchSettings, useApp, useSettings } from '../lib/store';
import { useDeckStyle } from '../lib/theme';
import type { ColorMode, CrossSide } from '../lib/types';
import { Btn, Fader, Knob, Seg, cx } from '../ui/controls';
import { Meter } from '../ui/Meter';

export const COLOR_MODES = (): { v: ColorMode; label: string }[] => [
  { v: 'filter', label: tr('Filtre', 'Filter') },
  { v: 'noise', label: tr('Souffle', 'Noise') },
  { v: 'crush', label: 'Crush' },
  { v: 'space', label: tr('Espace', 'Space') },
  { v: 'dubEcho', label: 'Dub echo' },
];
const eqText = (v: number) => (v <= 0.005 ? tr('coupé', 'kill') : db(20 * Math.log10(eqGain(v))));

function Eq({ d, band, label }: { d: number; band: 0 | 1 | 2; label: string }) {
  const g = useDeck(d, (s) => s.eq[band]);
  const kill = useDeck(d, (s) => ((s.eqKill >> band) & 1) === 1);
  return (
    <Knob value={eqKnob(g)} reset={0.5} label={label} format={eqText} onChange={(v) => deck(d, { t: 'eq', band, gain: eqGain(v) })}>
      <button type="button" className={cx('kill', kill && 'on')} aria-pressed={kill} title={tr(`Couper ${label}`, `Kill ${label}`)} onClick={() => deck(d, { t: 'eqKill', band, on: !kill })}>{label}</button>
    </Knob>
  );
}

function Strip({ d }: { d: number }) {
  const style = useDeckStyle(d);
  const trim = useDeck(d, (s) => s.trimDb);
  const auto = useDeck(d, (s) => s.autoGainDb);
  const color = useDeck(d, (s) => s.color);
  const mode = useDeck(d, (s) => s.colorMode);
  const fader = useDeck(d, (s) => s.fader);
  const pfl = useDeck(d, (s) => s.pfl);
  const side = useDeck(d, (s) => s.assign);
  const two = usePrefs((s) => s.eqBands === 2);
  const modes = COLOR_MODES();
  return (
    <div className="strip" style={style} role="group" aria-label={tr(`Voie ${d + 1}`, `Channel ${d + 1}`)}>
      <div className="strip-knobs">
      <Knob value={trim} min={-12} max={12} reset={0} label="Gain" format={(v) => `${db(v)}${auto ? ` (auto ${db(auto)})` : ''}`} onChange={(v) => deck(d, { t: 'trim', db: v })} />
      <Eq d={d} band={2} label={tr('Aigu', 'High')} />
      {!two && <Eq d={d} band={1} label={tr('Médium', 'Mid')} />}
      <Eq d={d} band={0} label={tr('Grave', 'Low')} />
      <Knob
        className="color-knob" value={color} min={-1} max={1} reset={0} label={modes[mode]?.label ?? ''}
        format={(v) => (Math.abs(v) < 0.01 ? tr('neutre', 'off') : `${v > 0 ? '+' : ''}${num(v * 100)} %`)} onChange={(v) => deck(d, { t: 'color', value: v })}
      >
        <button type="button" className="knob-label pick" title={tr('Choisir l’effet du bouton', 'Choose the knob effect')} onClick={(e) => menuUnder(e.currentTarget, modes.map((m, i) => ({ label: m.label, checked: i === mode, run: () => deck(d, { t: 'setColorMode', mode: m.v }) })))}>{modes[mode]?.label}</button>
      </Knob>
      </div>
      <div className="strip-side">
      <Btn small on={pfl} className="pfl solid" aria-label={tr(`Casque voie ${d + 1}`, `Cue channel ${d + 1}`)} onClick={() => deck(d, { t: 'cue', on: !pfl })}><Headphones size={13} /></Btn>
      <div className="strip-fader">
        <Fader value={fader} ticks={10} label={tr(`Volume ${d + 1}`, `Volume ${d + 1}`)} format={(v) => `${num(v * 100)} %`} onChange={(v) => deck(d, { t: 'fader', value: v })} />
        <Meter get={(e) => Math.max(e.decks[d]?.peak[0] ?? 0, e.decks[d]?.peak[1] ?? 0)} />
      </div>
      <Seg<CrossSide>
        className="assign" label={tr('Côté du crossfader', 'Crossfader side')} value={(['a', 'thru', 'b'] as const)[side] ?? 'thru'} onChange={(v) => deck(d, { t: 'assign', side: v })}
        options={[{ v: 'a', label: 'A' }, { v: 'thru', label: '•', title: 'Thru' }, { v: 'b', label: 'B' }]}
      />
      </div>
    </div>
  );
}

/** Trois bandes, ou deux et le filtre : le médium repasse alors au neutre, il ne reste pas coupé en cachette. */
function setBands(n: 2 | 3): void {
  if (n === 2) {
    for (let d = 0; d < 4; d++) {
      deck(d, { t: 'eq', band: 1, gain: 1 });
      deck(d, { t: 'eqKill', band: 1, on: false });
    }
  }
  setPrefs({ eqBands: n });
}

function Master() {
  const [master, booth, phones, mix, split, mic, talk] = [
    useEngine((e) => e.masterDb), useEngine((e) => e.boothDb), useEngine((e) => e.phonesDb), useEngine((e) => e.phonesMix),
    useEngine((e) => e.splitCue), useEngine((e) => e.micOn), useEngine((e) => e.talkover),
  ];
  const depth = useSettings((s) => s.mixer.talkoverDb);
  const bands = usePrefs((s) => s.eqBands);
  const g = (v: number) => db(v);
  return (
    <div className="strip master" role="group" aria-label={tr('Sorties', 'Outputs')}>
      <div className="strip-knobs">
      <Knob value={master} min={-40} max={12} reset={0} label="Master" format={g} onChange={(v) => mixer({ t: 'masterGain', db: v })} />
      <Knob value={booth} min={-40} max={12} reset={0} label="Booth" format={g} onChange={(v) => mixer({ t: 'boothGain', db: v })} />
      <Knob value={phones} min={-40} max={12} reset={0} label={tr('Casque', 'Phones')} format={g} onChange={(v) => mixer({ t: 'phonesGain', db: v })} />
      <Knob value={mix} reset={0} label="Cue / Mix" format={(v) => `${num(v * 100)} % master`} onChange={(v) => mixer({ t: 'phonesMix', value: v })} />
      </div>
      <div className="strip-side">
      <Btn small aria-label={tr('Mode de l’égaliseur', 'EQ mode')} title={tr('Mode de l’égaliseur', 'EQ mode')} onClick={(e) => menuUnder(e.currentTarget, [
        { label: tr('3 bandes', '3 bands'), checked: bands === 3, run: () => setBands(3) },
        { label: tr('2 bandes + filtre', '2 bands + filter'), checked: bands === 2, run: () => setBands(2) },
      ])}>EQ {bands}</Btn>
      <Btn small on={split} title={tr('Pré-écoute à gauche, master à droite', 'Cue left, master right')} onClick={() => mixer({ t: 'splitCue', on: !split })}>Split</Btn>
      <Btn small on={mic} tone="danger" action="mic" aria-label={tr('Micro', 'Mic')} onClick={() => mixer({ t: 'micOn', on: !mic })}><Mic size={13} /></Btn>
      <Btn small on={talk} title={tr('Baisse la musique quand vous parlez', 'Ducks the music while you talk')} onClick={() => mixer({ t: 'talkover', on: !talk, depthDb: depth })}>Talk</Btn>
      <div className="master-meters">
        <Meter get={(e) => e.masterPeak[0]} rms={(e) => e.masterRms} />
        <Meter get={(e) => e.masterPeak[1]} rms={(e) => e.masterRms} />
      </div>
      <Loudness />
      </div>
    </div>
  );
}

function Loudness() {
  const whole = useEngine((e) => Math.round(e.lufsI * 10) / 10);
  const s = useEngine((e) => Math.round(e.lufsS * 10) / 10);
  const lim = useEngine((e) => Math.round(e.limiterDb * 10) / 10);
  return (
    <button type="button" className="lufs" title={`${tr('Niveau perçu depuis la remise à zéro. Sur 3 s :', 'Loudness since the last reset. Over 3 s:')} ${s > -60 ? num(s, 1) : '--'} LUFS. ${tr('Cliquer : remettre la mesure à zéro', 'Click to reset')}`} onClick={() => mixer({ t: 'resetLoudness' })}>
      <b>{whole > -60 ? num(whole, 1) : '--'}</b> LUFS-I
      <i className={cx(lim < -0.1 && 'on')}>{lim < -0.1 ? `Lim ${num(lim, 1)}` : 'Lim'}</i>
    </button>
  );
}

const Curve = ({ d }: { d: string }) => <svg width="18" height="11" viewBox="0 0 20 11" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden><path d={d} /></svg>;

export function Crossfader() {
  const x = useEngine((e) => e.crossfader);
  const curve = useSettings((s) => s.mixer.curve);
  const rev = useApp((a) => a.mirror.crossfaderReverse);
  return (
    <div className="cross">
      <Fader horizontal value={x} min={-1} max={1} reset={0} ticks={10} label="Crossfader" format={(v) => (Math.abs(v) < 0.01 ? tr('centre', 'centre') : v < 0 ? `A ${num(-v * 100)} %` : `B ${num(v * 100)} %`)} onChange={(v) => mixer({ t: 'crossfader', value: v })} />
      <div className="cross-opts">
        <Seg<number> label={tr('Courbe', 'Curve')} value={curve < 0.2 ? 0 : curve < 0.75 ? 0.45 : 1} onChange={(v) => void patchSettings({ mixer: { curve: v } })} options={[
          { v: 0, label: <Curve d="M1 10 C7 9 9 7 10 5 C11 7 13 9 19 10" />, title: tr('Fondu doux', 'Smooth blend') }, { v: 0.45, label: <Curve d="M1 1 L9 10 M19 1 L11 10" />, title: tr('Mixage', 'Mixing') }, { v: 1, label: <Curve d="M2 1 V10 H18 V1" />, title: tr('Coupe, pour le scratch', 'Cut, for scratching') },
        ]} />
        <Btn small on={rev} className="square" aria-label={tr('Inverser le crossfader', 'Reverse crossfader')} title={tr('Inverser le crossfader', 'Reverse crossfader')} onClick={() => mixer({ t: 'crossfaderReverse', on: !rev })}><ArrowLeftRight size={12} /></Btn>
      </div>
    </div>
  );
}

export function Mixer({ four }: { four?: boolean }) {
  const order = four ? [2, 0, 1, 3] : [0, 1];
  return (
    <section className={cx('mixer', four && 'four')} aria-label={tr('Table de mixage', 'Mixer')}>
      <div className="strips">
        {order.map((d) => <Strip key={d} d={d} />)}
        <Master />
      </div>
      <Crossfader />
    </section>
  );
}
export const masterPlaying = () => engineState().decks.some((d) => d.playing);
