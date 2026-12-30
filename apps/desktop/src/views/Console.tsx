import { Check, CircleAlert, X } from 'lucide-react';
import { create } from 'zustand';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { num, tr } from '../lib/i18n';
import { Mk2Reader } from '../lib/mk2';
import { listen, onBytes } from '../lib/plug';
import { setPrefs } from '../lib/prefs';
import { closeModal, fail, toast } from '../lib/overlay';
import { catalog, onEvent, patchSettings, run, useApp, useSettings } from '../lib/store';
import { useDeckStyle } from '../lib/theme';
import { call } from '../lib/transport';
import type { Mk2Control } from '../lib/types';
import { Btn, Fader, Hold, Knob, Seg, cx } from '../ui/controls';

type Sim = { values: Record<string, number>; leds: Record<string, boolean> };
// L'un après l'autre : un relâcher qui double son appui laisserait le bouton enfoncé.
let sent: Promise<unknown> = Promise.resolve();
const input = (i: { type: 'button'; id: string; down: boolean } | { type: 'absolute'; id: string; value: number } | { type: 'relative'; id: string; ticks: number }) => {
  sent = sent.then(() => run({ op: 'hwSim', input: i }));
};

function Key({ id, label, sim, wide }: { id: string; label: string; sim: Sim; wide?: boolean }) {
  return (
    <Hold small className={cx('mk-key', wide && 'wide')} on={sim.leds[id] ?? false} data-led={sim.leds[id] === undefined ? undefined : ''} aria-label={catalog().mk2.controls.find((c) => c.id === id)?.label ?? id}
      onDown={() => input({ type: 'button', id, down: true })} onUp={() => input({ type: 'button', id, down: false })}>{label}</Hold>
  );
}
function Turn({ id, label, sim, size = 34 }: { id: string; label: string; sim: Sim; size?: number }) {
  return <Knob size={size} label={label} value={sim.values[id] ?? 128} min={0} max={255} reset={128} format={(v) => num(v)} onChange={(v) => input({ type: 'absolute', id, value: Math.round(v) })} />;
}

/** Encodeur sans fin : le geste envoie des crans relatifs, comme le vrai. */
function Encoder({ id, label, jog }: { id: string; label: string; jog?: boolean }) {
  const ticks = useSettings((s) => (jog ? s.mk2.jogTicks : s.mk2.pitchTicks));
  const [turn, setTurn] = useState(0);
  const last = useRef<{ a: number; rest: number } | null>(null);
  const angle = (e: React.PointerEvent) => {
    const r = e.currentTarget.getBoundingClientRect();
    return Math.atan2(e.clientY - r.top - r.height / 2, e.clientX - r.left - r.width / 2);
  };
  const send = (n: number) => {
    for (let k = n; k; k -= Math.sign(k) * Math.min(60, Math.abs(k))) input({ type: 'relative', id, ticks: Math.sign(k) * Math.min(60, Math.abs(k)) });
    setTurn((t) => t + n / ticks);
  };
  return (
    <div className="mk-enc">
      <div
        className={cx('mk-wheel', jog && 'jog')} role="slider" tabIndex={0} aria-label={label} aria-valuenow={Math.round(turn * 100)}
        onPointerDown={(e) => {
          e.currentTarget.setPointerCapture(e.pointerId);
          last.current = { a: angle(e), rest: 0 };
        }}
        onPointerMove={(e) => {
          const l = last.current;
          if (!l) return;
          const a = angle(e);
          let d = a - l.a;
          if (d > Math.PI) d -= Math.PI * 2;
          if (d < -Math.PI) d += Math.PI * 2;
          const x = l.rest + (d / (Math.PI * 2)) * ticks;
          const n = Math.trunc(x);
          last.current = { a, rest: x - n };
          if (n) send(n);
        }}
        onPointerUp={() => {
          last.current = null;
        }}
        onWheel={(e) => send(e.deltaY < 0 ? 1 : -1)}
        onKeyDown={(e) => {
          const n = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key];
          if (!n) return;
          e.preventDefault();
          e.stopPropagation();
          send(n);
        }}
      ><i style={{ transform: `rotate(${turn}turn)` }} /></div>
      <span className="knob-label">{label}</span>
    </div>
  );
}

function Side({ s, sim }: { s: 'a' | 'b'; sim: Sim }) {
  const style = useDeckStyle(s === 'a' ? 0 : 1);
  const k = (id: string, label: string, wide?: boolean) => <Key key={id} id={`${s}.${id}`} label={label} sim={sim} wide={wide} />;
  return (
    <div className={cx('mk-side', s)} style={style}>
      <div className="mk-row">{k('mode', 'Mode')}{k('btn1', '1 FX')}{k('btn2', '2 CUE')}{k('btn3', '3 LOOP')}</div>
      <div className="mk-mid">
        <Encoder id={`${s}.jog`} label={`Jog ${s.toUpperCase()}`} jog />
        <div className="mk-col">
          <Encoder id={`${s}.pitch`} label="Pitch" />
          <div className="mk-row">{k('bendDown', '−')}{k('bendUp', '+')}</div>
          {k('masterTempo', 'Master Tempo', true)}
          {k('sync', 'Auto-Beat', true)}
        </div>
      </div>
      <div className="mk-row">{k('prev', '|◂')}{k('next', '▸|')}{k('cue', 'CUE', true)}{k('play', '▸ ❙❙', true)}</div>
    </div>
  );
}

/** Contrôleur virtuel : passe par le même pilote qu'un vrai, octets HID ou messages MIDI compris. */
export function VirtualConsole() {
  const mode = useApp((a) => a.hardware.simulator);
  const [sim, setSim] = useState<Sim>({ values: {}, leds: {} });
  useEffect(() => {
    void call<Sim | null>({ op: 'hwSimState' }).then((s) => s && setSim(s)).catch(fail);
    return onEvent('sim', (e) => setSim(e.state));
  }, []);
  const mix = (s: 'a' | 'b') => (
    <div className="mk-strip">
      <Turn id={`${s}.high`} label={tr('Aigu', 'High')} sim={sim} /><Turn id={`${s}.mid`} label={tr('Médium', 'Mid')} sim={sim} /><Turn id={`${s}.low`} label={tr('Grave', 'Low')} sim={sim} />
      <Fader value={sim.values[`${s}.volume`] ?? 0} max={255} ticks={10} label={`Volume ${s.toUpperCase()}`} format={(v) => num(v)} onChange={(v) => input({ type: 'absolute', id: `${s}.volume`, value: Math.round(v) })} />
    </div>
  );
  const joy = (x: number, y: number) => {
    input({ type: 'absolute', id: 'joyX', value: x });
    input({ type: 'absolute', id: 'joyY', value: y });
  };
  return (
    <section className="panel mk2">
      <header>
        <b>{tr('Contrôleur virtuel', 'Virtual controller')}</b>
        <span className="grow" />
        <Seg<string> label={tr('Simulateur', 'Simulator')} value={mode ?? 'off'} options={[{ v: 'off', label: tr('Arrêté', 'Off') }, { v: 'hid', label: 'HID' }, { v: 'midi', label: 'MIDI' }]} onChange={(v) => void run({ op: 'hwSimulator', transport: v === 'off' ? null : v })} />
      </header>
      {mode ? (
        <div className="mk-plate" data-testid="mk2">
          <Side s="a" sim={sim} />
          <div className="mk-center">
            <div className="mk-row">{['a.load', 'b.load'].map((id) => <Key key={id} id={id} label={`Load ${id[0]?.toUpperCase() ?? ''}`} sim={sim} wide />)}</div>
            <div className="mk-strips">{mix('a')}
              <div className="mk-joy" role="group" aria-label="Joystick">
                {([['↑', 128, 0], ['←', 0, 128], ['→', 255, 128], ['↓', 128, 255]] as const).map(([l, x, y]) => <Hold small key={l} aria-label={`Joystick ${l}`} disabled={mode === 'midi'} onDown={() => joy(x, y)} onUp={() => joy(128, 128)}>{l}</Hold>)}
              </div>
              {mix('b')}</div>
            <Fader horizontal value={sim.values.crossfader ?? 128} max={255} reset={128} ticks={10} label="Crossfader" format={(v) => num(v)} onChange={(v) => input({ type: 'absolute', id: 'crossfader', value: Math.round(v) })} />
            <div className="mk-row">
              <Key id="a.source" label={tr('Source A', 'Source A')} sim={sim} /><Key id="a.pfl" label="🎧 A" sim={sim} /><Key id="split" label="Split" sim={sim} /><Key id="mix" label="Mix" sim={sim} /><Key id="b.pfl" label="🎧 B" sim={sim} /><Key id="b.source" label={tr('Source B', 'Source B')} sim={sim} />
            </div>
          </div>
          <Side s="b" sim={sim} />
        </div>
      ) : <p className="hint">{tr('Sans contrôleur sous la main, activez la version HID ou MIDI : chaque geste passe par le même chemin qu’avec un vrai, voyants compris.', 'No controller at hand? Turn on the HID or MIDI version: every gesture takes the same path as with a real one, LEDs included.')}</p>}
    </section>
  );
}

interface Seen { ok: boolean; min?: number; max?: number; ticks?: number; skipped?: boolean }

const ask = (c: Mk2Control): string => {
  if (c.type === 'button') return tr(`Appuyez sur « ${c.label} »`, `Press “${c.label}”`);
  if (c.type === 'absolute') return tr(`Déplacez « ${c.label} » d’une butée à l’autre`, `Move “${c.label}” from one end to the other`);
  return tr(`Faites un tour complet de « ${c.label} » vers la droite, puis validez`, `Turn “${c.label}” clockwise by exactly one full turn, then confirm`);
};

export const useWizard = create<{ on: boolean }>(() => ({ on: false }));
/** Dans la page et non dans une fenêtre : le contrôleur virtuel reste utilisable à côté. */
export function openWizard(): void {
  closeModal();
  setPrefs({ layout: 'diag' });
  useWizard.setState({ on: true });
}

/** Assistant de test et de calibration : chaque commande est vérifiée sur les octets reçus. */
export function ConsoleWizard() {
  const close = () => useWizard.setState({ on: false });
  const devices = useApp((a) => a.hardware.devices);
  const sim = useApp((a) => a.hardware.simulator);
  const layout = catalog().mk2;
  const [step, setStep] = useState(-1);
  const [seen, setSeen] = useState<Record<string, Seen>>({});
  const [last, setLast] = useState('');
  const midi = sim ? sim === 'midi' : devices.some((d) => d.connected && d.transport.toLowerCase() === 'midi') && !devices.some((d) => d.connected && d.transport.toLowerCase() === 'hid');
  const steps = useMemo(() => layout.controls.filter((c) => !midi || c.midi !== null), [layout, midi]);
  const cur = step >= 0 ? steps[step] : undefined;
  const reader = useMemo(() => new Mk2Reader(layout), [layout]);
  const live = useRef({ cur, step });
  useEffect(() => {
    live.current = { cur, step };
  });
  const next = useCallback(() => setStep((s) => s + 1), []);

  // Renouvelé à chaque étape : sans nouvelles de l'assistant, la console reprend la main d'elle-même.
  useEffect(() => listen(true), [step]);
  useEffect(() => () => listen(false), []);
  useEffect(() => onBytes((e) => {
    for (const x of reader.read(e.bytes)) {
      const label = layout.controls.find((c) => c.id === x.id)?.label ?? x.id;
      setLast(`${label} : ${x.type === 'button' ? (x.down ? tr('enfoncé', 'down') : tr('relâché', 'up')) : x.type === 'absolute' ? x.value : x.ticks}`);
      const c = live.current.cur;
      if (!c || c.id !== x.id) continue;
      if (x.type === 'button' && !x.down) {
        setSeen((s) => ({ ...s, [x.id]: { ok: true } }));
        next();
      } else if (x.type === 'absolute') {
        setSeen((s) => {
          const o = s[x.id];
          const min = Math.min(o?.min ?? 255, x.value);
          const max = Math.max(o?.max ?? 0, x.value);
          return { ...s, [x.id]: { min, max, ok: max - min >= 200 } };
        });
      } else if (x.type === 'relative') setSeen((s) => ({ ...s, [x.id]: { ok: Math.abs((s[x.id]?.ticks ?? 0) + x.ticks) >= 8, ticks: (s[x.id]?.ticks ?? 0) + x.ticks } }));
    }
  }), [layout, next, reader]);

  const here = cur ? seen[cur.id] : undefined;
  const finish = () => {
    const turn = (ids: string[]) => {
      const v = ids.map((i) => Math.abs(seen[i]?.ticks ?? 0)).filter((n) => n >= 8);
      return v.length ? Math.round(v.reduce((a, b) => a + b, 0) / v.length) : null;
    };
    const jogTicks = turn(['a.jog', 'b.jog']);
    const pitchTicks = turn(['a.pitch', 'b.pitch']);
    void patchSettings({ mk2: { ...(jogTicks ? { jogTicks } : {}), ...(pitchTicks ? { pitchTicks } : {}) } });
    toast('success', tr('Calibration enregistrée', 'Calibration saved'));
    close();
  };
  const ok = steps.filter((c) => seen[c.id]?.ok).length;

  if (step < 0) {
    return (
      <>
        <p className="lead">{tr(`L’assistant vérifie les ${steps.length} commandes une par une, à partir de ce que le contrôleur envoie vraiment, puis mesure la résolution des jogs et des encodeurs de pitch.`, `The assistant checks the ${steps.length} controls one by one from what the controller really sends, then measures the jog and pitch encoder resolution.`)}</p>
        {!devices.some((d) => d.connected) && !sim && <p className="result"><CircleAlert size={14} /> {tr('Aucun contrôleur détecté. Branchez le vôtre, ou activez le contrôleur virtuel dans la vue Diagnostic.', 'No controller detected. Plug yours in, or turn on the virtual controller in the Diagnostics view.')}</p>}
        <div className="actions"><Btn className="primary" onClick={next}>{tr('Commencer', 'Start')}</Btn></div>
      </>
    );
  }
  if (!cur) {
    const bad = steps.filter((c) => !seen[c.id]?.ok);
    return (
      <>
        <p className="lead">{tr(`${ok} commandes sur ${steps.length} répondent correctement.`, `${ok} of ${steps.length} controls respond correctly.`)}</p>
        {bad.length > 0 && <ul className="wiz-bad">{bad.map((c) => <li key={c.id}><X size={13} /> {c.label}{seen[c.id]?.max !== undefined && ` (${seen[c.id]?.min ?? 0} – ${seen[c.id]?.max ?? 0})`}</li>)}</ul>}
        <p>{tr('Voyants : ils suivent l’état de l’application. Chargez un morceau et lancez la lecture : celui du bouton Lecture doit s’allumer.', 'LEDs follow the application. Load a track and press play: the Play LED should light up.')}</p>
        <div className="actions">
          <Btn onClick={() => {
            setSeen({});
            setStep(0);
          }}>{tr('Recommencer', 'Start again')}</Btn>
          <Btn onClick={() => {
            const report = steps.map((c) => `${seen[c.id]?.ok ? 'OK ' : 'KO '} ${c.id}${seen[c.id]?.ticks !== undefined ? ` ticks=${seen[c.id]?.ticks ?? 0}` : ''}${seen[c.id]?.max !== undefined ? ` ${seen[c.id]?.min ?? 0}-${seen[c.id]?.max ?? 0}` : ''}`).join('\n');
            void navigator.clipboard.writeText(`${layout.name} (${midi ? 'MIDI' : 'HID'})\n${report}\n`).then(() => toast('success', tr('Rapport copié', 'Report copied')));
          }}>{tr('Copier le rapport', 'Copy report')}</Btn>
          <Btn className="primary" onClick={finish}>{tr('Enregistrer la calibration', 'Save calibration')}</Btn>
        </div>
      </>
    );
  }
  return (
    <div className="wizard">
      <div className="progress"><i style={{ width: `${(step / steps.length) * 100}%` }} /><span>{step + 1} / {steps.length}</span></div>
      <h2 data-control={cur.id}>{ask(cur)}</h2>
      {here?.max !== undefined && <div className="wiz-range"><i style={{ left: `${((here.min ?? 0) / 255) * 100}%`, right: `${100 - (here.max / 255) * 100}%` }} /></div>}
      {here?.ticks !== undefined && <p className="wiz-ticks">{num(Math.abs(here.ticks))} {tr('crans', 'ticks')}</p>}
      <p className="hint">{tr('Dernier signal reçu', 'Last signal received')} : {last || tr('aucun', 'none')}</p>
      <div className="actions">
        <Btn disabled={step === 0} onClick={() => setStep(step - 1)}>{tr('Précédent', 'Back')}</Btn>
        <Btn onClick={() => {
          setSeen((s) => ({ ...s, [cur.id]: { ok: false, skipped: true } }));
          next();
        }}>{tr('Ne répond pas', 'No response')}</Btn>
        <Btn className="primary" disabled={!here?.ok} onClick={next}><Check size={14} /> {tr('Valider', 'Confirm')}</Btn>
      </div>
    </div>
  );
}
