import { Mic, MicOff } from 'lucide-react';
import { mixer, useEngine } from '../lib/engine';
import { openSettings } from '../lib/actions';
import { db, percent } from '../lib/format';
import { tr } from '../lib/i18n';
import { patchSettings, useApp, useSettings } from '../lib/store';
import { Btn, Knob } from '../ui/controls';
import { Meter } from '../ui/Meter';

/** Micro : niveau, égaliseur, réverbération, porte de bruit et baisse automatique de la musique. */
export function MicDock() {
  const on = useEngine((e) => e.micOn);
  const talk = useEngine((e) => e.talkover);
  const m = useSettings((s) => s.mixer);
  const input = useApp((a) => a.audio?.input ?? null);
  // Les réglages du micro sont conservés : ils passent par les préférences, qui les renvoient au moteur.
  const set = (p: Record<string, unknown>) => void patchSettings({ mixer: p });
  const eq = (i: number, v: number) => set({ micEq: m.micEq.map((x, k) => (k === i ? v : x)) });
  return (
    <div className="mic-dock">
      <div className="mic-main">
        <Btn className="mic-btn" on={on} tone="danger" action="mic" onClick={() => mixer({ t: 'micOn', on: !on })}>{on ? <Mic size={22} /> : <MicOff size={22} />} {on ? tr('Micro ouvert', 'Mic on') : tr('Micro fermé', 'Mic off')}</Btn>
        <Btn on={talk} action="talkover" onClick={() => mixer({ t: 'talkover', on: !talk, depthDb: m.talkoverDb })}>Talkover</Btn>
        <Meter horizontal get={(e) => e.micPeak} />
        <p className="hint">{input ? input : <>{tr('Aucune entrée choisie.', 'No input selected.')} <button type="button" className="link" onClick={() => openSettings('audio')}>{tr('Choisir l’entrée du micro', 'Choose the mic input')}</button></>}</p>
      </div>
      <div className="mic-knobs">
        <Knob size={48} value={m.micGainDb} min={-40} max={24} reset={0} label={tr('Niveau', 'Level')} format={(v) => db(v)} onChange={(v) => set({ micGainDb: v })} />
        <Knob size={48} value={m.micEq[2]} min={-24} max={12} reset={0} label={tr('Aigu', 'High')} format={(v) => db(v)} onChange={(v) => eq(2, v)} />
        <Knob size={48} value={m.micEq[1]} min={-24} max={12} reset={0} label={tr('Médium', 'Mid')} format={(v) => db(v)} onChange={(v) => eq(1, v)} />
        <Knob size={48} value={m.micEq[0]} min={-24} max={12} reset={0} label={tr('Grave', 'Low')} format={(v) => db(v)} onChange={(v) => eq(0, v)} />
        <Knob size={48} value={m.micReverb} min={0} max={1} reset={0} label={tr('Réverbération', 'Reverb')} format={percent} onChange={(v) => set({ micReverb: v })} />
        <Knob size={48} value={m.micGateDb} min={-90} max={0} reset={-50} label={tr('Porte de bruit', 'Noise gate')} format={(v) => db(v, 0)} onChange={(v) => set({ micGateDb: v })} />
        <Knob size={48} value={m.talkoverDb} min={-40} max={0} reset={-12} label={tr('Baisse musique', 'Music duck')} format={(v) => db(v, 0)} onChange={(v) => set({ talkoverDb: v })} />
      </div>
    </div>
  );
}
