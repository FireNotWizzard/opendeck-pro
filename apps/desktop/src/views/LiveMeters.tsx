import { X } from 'lucide-react';
import type { ReactNode } from 'react';
import { useEngine } from '../lib/engine';
import { num, tr } from '../lib/i18n';
import { setPrefs, usePrefs } from '../lib/prefs';
import { useApp } from '../lib/store';
import { cx } from '../ui/controls';

function Item({ name, bad, id, children }: { name: string; bad?: boolean; id?: string; children: ReactNode }) {
  return <span className={cx(bad && 'wrong')} data-testid={id}><small>{name}</small> {children}</span>;
}

/** Bande de mesures, à garder sous les yeux pendant un essai ou une soirée. */
export function LiveMeters() {
  const on = usePrefs((s) => s.meters);
  return on ? <Band /> : null;
}

function Band() {
  const audio = useApp((a) => a.audio);
  const analysis = useApp((a) => a.analysis);
  const pads = useApp((a) => a.hardware.devices.some((d) => d.connected));
  // Un seul abonnement, arrondi à ce qui s'affiche : rien ne se redessine pour rien.
  const v = useEngine((e) => [e.triggerMs.toFixed(1), Math.round(e.dspLoad * 100), Math.round(e.dspPeak * 100), e.xruns, e.overruns, e.cpu, Math.round(e.ramMb), e.midiRate, e.droppedCmds].join('|')).split('|').map(Number);
  const [wait = 0, load = 0, peak = 0, xruns = 0, slow = 0, cpu = 0, ram = 0, rate = 0, lost = 0] = v;
  const left = analysis.pending + analysis.running;
  return (
    <div className="meters-bar" role="group" aria-label={tr('Mesures en direct', 'Live metrics')} data-testid="live-meters">
      <Item name={tr('Latence audio', 'Audio latency')} bad={!audio}>{audio ? `${num(audio.latencyMs, 1)} ms` : tr('pas de son', 'no audio')}</Item>
      <Item name={tr('Pad → son', 'Pad → sound')}>{audio && wait > 0 ? `${num(wait + audio.latencyMs, 1)} ms` : '--'}</Item>
      {audio && <Item name={tr('Carte son', 'Sound card')}>{num(audio.deviceRate / 1_000, 1)} kHz, {num(audio.bufferFrames)} {tr('trames', 'frames')}</Item>}
      <Item name={tr('Calcul audio', 'DSP load')} bad={peak >= 90}>{num(load)} % ({tr('crête', 'peak')} {num(peak)} %)</Item>
      <Item name={tr('Coupures', 'XRUN')} bad={xruns + slow > 0} id="meters-xruns">{num(xruns)}{slow > 0 && ` + ${num(slow)} ${tr('blocs lents', 'slow blocks')}`}</Item>
      <Item name={tr('Application', 'App')}>{num(cpu)} %, {num(ram)} {tr('Mo', 'MB')}</Item>
      <Item name={tr('Analyse', 'Analysis')}>{left ? tr(`${left} en cours`, `${left} left`) : tr('au repos', 'idle')}</Item>
      <Item name="MIDI" id="meters-midi" bad={lost > 0}>{pads ? `${num(rate)} msg/s, ${num(lost)} ${tr('perdu', 'lost')}` : tr('aucun contrôleur', 'no controller')}</Item>
      <button type="button" className="icon tiny" aria-label={tr('Cacher les mesures', 'Hide metrics')} title={tr('Cacher les mesures', 'Hide metrics')} onClick={() => setPrefs({ meters: false })}><X size={12} /></button>
    </div>
  );
}
