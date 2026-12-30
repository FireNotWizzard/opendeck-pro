import { Check, RefreshCw, X } from 'lucide-react';
import { useRef, useState } from 'react';
import { engineState, useEngine } from '../lib/engine';
import { useCanvasSize, useFrame } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { setPrefs, usePrefs } from '../lib/prefs';
import { fail, pickSave, toast } from '../lib/overlay';
import { run, useApp } from '../lib/store';
import { openSettings } from '../lib/actions';
import { call } from '../lib/transport';
import { Btn, Empty, Switch } from '../ui/controls';
import { MidiMonitor } from './MidiMonitor';
import { Bench, openBench, useBench } from './Bench';
import { ConsoleWizard, VirtualConsole, openWizard, useWizard } from './Console';

/** Charge du calcul audio sur la dernière minute. */
function Load() {
  const ref = useRef<HTMLCanvasElement | null>(null);
  const size = useCanvasSize();
  const hist = useRef<{ load: number; peak: number }[]>([]);
  const at = useRef(0);
  useFrame((now) => {
    if (now - at.current < 200) return;
    at.current = now;
    const e = engineState();
    hist.current.push({ load: e.dspLoad, peak: e.dspPeak });
    if (hist.current.length > 300) hist.current.shift();
    const c = ref.current;
    const g = c?.getContext('2d');
    if (!c || !g) return;
    const s = getComputedStyle(c);
    g.clearRect(0, 0, c.width, c.height);
    const dx = c.width / 300;
    const bar = (k: 'load' | 'peak', color: string) => {
      g.fillStyle = color;
      hist.current.forEach((h, i) => {
        const y = Math.min(1, h[k]) * c.height;
        g.fillRect(c.width - (hist.current.length - i) * dx, c.height - y, Math.max(1, dx - 0.5), y);
      });
    };
    bar('peak', s.getPropertyValue('--key-2'));
    bar('load', s.getPropertyValue('--ok'));
  });
  return <canvas className="diag-load" role="img" aria-label={tr('Charge audio sur une minute', 'Audio load over one minute')} ref={(c) => {
    ref.current = c;
    size(c);
  }} />;
}

interface Test { ok: boolean; gainErrorDb: number; thdnDb: number; latencySamples: number; worstBlockMs: number; budgetMs: number; finite: boolean }

function SelfTest() {
  const [r, setR] = useState<Test | null>(null);
  const [busy, setBusy] = useState(false);
  const go = () => {
    setBusy(true);
    call<Test>({ op: 'selfTest' }).then(setR).catch(fail).finally(() => setBusy(false));
  };
  return (
    <>
      <div className="line"><Btn disabled={busy} data-testid="self-test" onClick={go}>{busy ? <span className="spin" /> : null} {tr('Tester la chaîne audio', 'Test the audio chain')}</Btn>
        {r && <b className={r.ok ? 'good' : 'wrong'}>{r.ok ? <Check size={14} /> : <X size={14} />} {r.ok ? tr('Tout est conforme', 'All good') : tr('Écart détecté', 'Problem found')}</b>}</div>
      {r && (
        <dl>
          <dt>{tr('Erreur de gain', 'Gain error')}</dt><dd>{num(r.gainErrorDb, 3)} dB</dd>
          <dt>{tr('Distorsion et bruit', 'THD+N')}</dt><dd>{num(r.thdnDb, 1)} dB</dd>
          <dt>{tr('Latence interne', 'Internal latency')}</dt><dd>{num(r.latencySamples)} {tr('échantillons', 'samples')}</dd>
          <dt>{tr('Bloc le plus long', 'Slowest block')}</dt><dd>{num(r.worstBlockMs, 2)} / {num(r.budgetMs, 2)} ms</dd>
        </dl>
      )}
    </>
  );
}

export function DiagnosticsView() {
  const audio = useApp((a) => a.audio);
  const devices = useApp((a) => a.hardware.devices);
  const version = useApp((a) => a.version);
  const wizard = useWizard((s) => s.on);
  const bench = useBench((s) => s.device);
  const ready = devices.find((d) => d.connected && (d.support === 'builtin' || d.support === 'user'));
  const v = useEngine((e) => `${Math.round(e.dspLoad * 100)}|${Math.round(e.dspPeak * 100)}|${e.xruns}|${e.overruns}|${e.droppedCmds}|${e.cpu}|${Math.round(e.ramMb)}|${e.sampleRate}|${e.bufferFrames}|${Math.round(e.triggerMs * 10)}|${Math.round(e.triggerPeakMs * 10)}`).split('|');
  const meters = usePrefs((s) => s.meters);
  const save = async () => {
    const path = await pickSave(tr('Exporter le diagnostic', 'Export diagnostics'), 'opendeck-diagnostic.json', 'json');
    if (path) call<string>({ op: 'diagnosticSave', path }).then((p) => toast('success', tr(`Diagnostic écrit : ${p}`, `Diagnostics written: ${p}`))).catch(fail);
  };
  return (
    <main className="stage diag">
      <section className="panel">
        <header><b>{tr('Moteur audio', 'Audio engine')}</b><span className="grow" /><Btn small onClick={() => openSettings('audio')}>{tr('Réglages audio', 'Audio settings')}</Btn></header>
        <Load />
        <dl className="diag-list">
          <dt>{tr('Sortie', 'Output')}</dt><dd>{audio?.output ?? tr('aucune', 'none')} {audio && <small>({audio.mode})</small>}</dd>
          {audio?.message && <><dt>{tr('Message', 'Message')}</dt><dd className="wrong">{audio.message}</dd></>}
          <dt>{tr('Latence', 'Latency')}</dt><dd>{audio ? `${num(audio.latencyMs, 1)} ms` : ''} <small>{v[8]} {tr('trames', 'frames')}, {num(Number(v[7]) / 1000, 1)} kHz</small></dd>
          <dt>{tr('Charge du calcul', 'DSP load')}</dt><dd>{v[0]} % <small>{tr(`crête ${v[1] ?? 0} %`, `peak ${v[1] ?? 0}%`)}</small></dd>
          <dt>{tr('Coupures (XRUN)', 'Dropouts (XRUN)')}</dt><dd className={v[2] === '0' ? 'good' : 'wrong'}>{v[2]} <small>{tr(`${v[3] ?? 0} blocs trop longs`, `${v[3] ?? 0} slow blocks`)}</small></dd>
          <dt>{tr('Commandes perdues', 'Dropped commands')}</dt><dd className={v[4] === '0' ? 'good' : 'wrong'}>{v[4]}</dd>
          <dt>{tr('Du pad au son', 'Pad to sound')}</dt><dd>{Number(v[10]) ? `${num(Number(v[9]) / 10, 1)} ms` : '--'} <small>{tr(`au pire ${num(Number(v[10]) / 10, 1)} ms, avant la carte son`, `worst ${num(Number(v[10]) / 10, 1)} ms, before the sound card`)}</small></dd>
          <dt>{tr('Processeur, mémoire', 'CPU, memory')}</dt><dd>{v[5]} %, {v[6]} {tr('Mo', 'MB')}</dd>
        </dl>
        <Switch on={meters} onChange={(on) => setPrefs({ meters: on })} label={tr('Garder les mesures en bas de tous les écrans', 'Keep the metrics at the bottom of every screen')} />
        <SelfTest />
      </section>
      <section className="panel">
        <header><b>{tr('Contrôleurs', 'Controllers')}</b><span className="grow" /><Btn small onClick={() => void run({ op: 'hwRescan' })}><RefreshCw size={12} /> {tr('Rechercher', 'Rescan')}</Btn></header>
        {devices.map((d) => (
          <div className="device" key={`${d.name}${d.transport}`}><i data-on={d.connected || undefined} /><span className="grow">{d.name}<small>{d.problem ?? (d.support === 'none' ? tr('à configurer', 'to set up') : (d.profile ?? d.transport))}</small></span><span className="chip">{d.transport === 'simulator' ? tr('virtuel', 'virtual') : d.transport.toUpperCase()}</span></div>
        ))}
        {!devices.length && <Empty title={tr('Aucun contrôleur branché', 'No controller connected')} />}
        <div className="line wrap"><Btn onClick={() => openSettings('midi')}>{tr('Configurer un contrôleur', 'Set up a controller')}</Btn>{devices.some((d) => d.connected && d.support === 'driver') && <Btn onClick={openWizard}>{tr('Tester et calibrer', 'Test and calibrate')}</Btn>}{ready && <Btn onClick={() => openBench(ready.name)}>{tr('Tester les boutons et les voyants', 'Test buttons and LEDs')}</Btn>}</div>
        <MidiMonitor />
        <h3>{tr('Rapport', 'Report')}</h3>
        <p className="hint">{tr(`OpenDeck Pro ${version}. Le rapport ne contient ni chemin personnel, ni nom de morceau, ni mot de passe.`, `OpenDeck Pro ${version}. The report contains no personal paths, track names or passwords.`)}</p>
        <Btn data-testid="diag-export" onClick={() => void save()}>{tr('Exporter le diagnostic anonymisé…', 'Export anonymized diagnostics…')}</Btn>
      </section>
      {wizard && <section className="panel wiz"><header><b>{tr('Test et calibration', 'Test and calibration')}</b><span className="grow" /><button type="button" className="icon" aria-label={tr('Fermer', 'Close')} onClick={() => useWizard.setState({ on: false })}><X size={16} /></button></header><ConsoleWizard /></section>}
      {bench !== null && <Bench key={bench} name={bench} />}
      <VirtualConsole />
    </main>
  );
}
