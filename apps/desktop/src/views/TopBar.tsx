import { Circle, Command, MonitorPlay, Moon, Radio, Settings as Gear, Sun, Usb } from 'lucide-react';
import { useRef } from 'react';
import { LAYOUTS, openSettings, openVisuals, toggleDay, toggleRecord } from '../lib/actions';
import { engineState, mixer, useEngine } from '../lib/engine';
import { bytes, percent, time } from '../lib/format';
import { useFrame } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { menuUnder, prompt, useOverlay, type MenuItem } from '../lib/overlay';
import { setPrefs, usePrefs } from '../lib/prefs';
import { patchSettings, run, useApp } from '../lib/store';
import { cx } from '../ui/controls';
import { Logo } from '../ui/Logo';
import { Meter } from '../ui/Meter';

function Clock() {
  const dots = useRef<HTMLSpanElement>(null);
  const bpm = useEngine((e) => e.clockBpm);
  useFrame(() => {
    const b = ((Math.floor(engineState().clockBeat) % 4) + 4) % 4;
    dots.current?.setAttribute('data-beat', String(b));
  });
  return (
    <button type="button" className="master-clock" title={tr('Tempo général. Cliquer pour le fixer quand aucun deck ne mène', 'Master tempo. Click to set it when no deck leads')} onClick={() => {
      void prompt(tr('Tempo interne (BPM)', 'Internal tempo (BPM)'), num(bpm, 2).replace(',', '.')).then((v) => {
        const n = Number((v ?? '').replace(',', '.'));
        if (n >= 40 && n <= 300) mixer({ t: 'internalBpm', bpm: n });
      });
    }}>
      <span ref={dots} className="beat-dots" aria-hidden><i /><i /><i /><i /></span>
      <b>{num(bpm, 2)}</b>
    </button>
  );
}

function Live() {
  const rec = useApp((a) => a.recording);
  const cast = useApp((a) => a.broadcast);
  const settings = useApp((a) => a.settings.record);
  const items = (): MenuItem[] => [
    { label: rec ? tr('Arrêter l’enregistrement', 'Stop recording') : tr('Enregistrer le mix', 'Record the mix'), run: () => void toggleRecord() },
    { sep: true, label: '' },
    ...(['wav', 'flac', 'ogg', 'mp3'] as const).map((f): MenuItem => ({ label: f.toUpperCase(), checked: settings.format === f, disabled: !!rec, run: () => void patchSettings({ record: { format: f } }) })),
    { label: tr('Un fichier par morceau', 'One file per track'), checked: settings.split, disabled: !!rec, run: () => void patchSettings({ record: { split: !settings.split } }) },
    { sep: true, label: '' },
    { label: tr('Réglages d’enregistrement et de diffusion', 'Recording and broadcast settings'), run: () => openSettings('record') },
  ];
  return (
    <div className="live">
      <button type="button" className={cx('live-btn', rec && 'rec')} data-testid="record" aria-pressed={!!rec} title={rec ? rec.name : tr('Enregistrer le mix. Clic droit : format', 'Record the mix. Right click: format')} onClick={() => void toggleRecord()} onContextMenu={(e) => {
        e.preventDefault();
        menuUnder(e.currentTarget, items());
      }}>
        <Circle size={11} fill="currentColor" /> {rec ? time(rec.seconds) : 'REC'}
      </button>
      <button
        type="button" className={cx('live-btn', cast && 'air', cast?.state === 'error' && 'bad')} aria-pressed={!!cast} title={cast?.message ?? (cast ? `${cast.title} · ${bytes(cast.bytes)}` : tr('Diffuser sur Icecast ou Shoutcast. Clic droit : réglages', 'Broadcast to Icecast or Shoutcast. Right click: settings'))}
        onClick={() => void run({ op: cast ? 'broadcastStop' : 'broadcastStart' })} onContextMenu={(e) => {
          e.preventDefault();
          openSettings('record');
        }}
      >
        <Radio size={13} /> {cast ? time(cast.seconds) : 'LIVE'}
      </button>
    </div>
  );
}

function Hud() {
  const audio = useApp((a) => a.audio);
  const cpu = useEngine((e) => e.cpu);
  const ram = useEngine((e) => e.ramMb);
  const load = useEngine((e) => Math.round(e.dspLoad * 100) / 100);
  const xruns = useEngine((e) => e.xruns);
  // Un contrôleur prêt passe devant un appareil MIDI à configurer.
  const pad = useApp((a) => a.hardware.devices.find((d) => d.connected && d.support !== 'none') ?? a.hardware.devices.find((d) => d.connected || d.problem));
  const jobs = useApp((a) => a.jobs).filter((j) => j.state === 'running');
  const analysis = useApp((a) => a.analysis);
  const busy = analysis.pending + analysis.running;
  return (
    <div className="hud">
      {(busy > 0 || jobs.length > 0) && (
        <button type="button" className="hud-item busy" onClick={(e) => menuUnder(e.currentTarget, [
          ...(busy ? [{ label: tr(`Analyse : ${busy} restants`, `Analysis: ${busy} left`), hint: tr('arrêter', 'stop'), run: () => void run({ op: 'analysisCancel' }) }] : []),
          ...jobs.map((j) => ({ label: `${j.label} · ${percent(j.progress)}`, hint: tr('annuler', 'cancel'), run: () => void run({ op: 'jobCancel', id: j.id }) })),
        ])}>
          <i className="spin" /> {jobs[0] ? percent(jobs[0].progress) : busy}
        </button>
      )}
      <button type="button" className={cx('hud-item', audio?.message && 'warn')} onClick={() => openSettings('audio')} title={audio ? `${audio.output} · ${audio.bufferFrames} / ${audio.deviceRate} Hz${audio.message ? `\n${audio.message}` : ''}` : tr('Aucune sortie audio', 'No audio output')}>
        <b>{audio ? num(audio.latencyMs, 1) : '--'}</b> ms
      </button>
      <span className={cx('hud-item', load > 0.7 && 'warn')} title={tr('Charge du calcul audio', 'Audio processing load')}><b>{num(load * 100)}</b> % DSP</span>
      <span className={cx('hud-item', xruns > 0 && 'warn')} title={tr('Coupures audio depuis le démarrage', 'Audio dropouts since start')}><b>{xruns}</b> XRUN</span>
      <span className="hud-item wide" title={tr('Processeur et mémoire de l’application', 'Application CPU and memory')}><b>{cpu}</b> % <b>{ram}</b> {tr('Mo', 'MB')}</span>
      <button type="button" className={cx('hud-item hud-pad', pad?.connected && pad.support !== 'none' && 'ok', pad?.problem && 'warn')} onClick={() => openSettings('midi')} title={pad ? `${pad.name}${pad.problem ? `\n${pad.problem}` : pad.support === 'none' ? `\n${tr('À configurer', 'To set up')}` : ''}` : tr('Aucun contrôleur', 'No controller')}>
        <Usb size={13} /> <span>{pad?.connected ? pad.name : '--'}</span>
      </button>
    </div>
  );
}

export function TopBar() {
  const layout = usePrefs((s) => s.layout);
  const day = usePrefs((s) => s.day);
  return (
    <header className="topbar">
      <div className="brand"><Logo height={26} /></div>
      <nav className="layouts" aria-label={tr('Vues', 'Views')}>
        {LAYOUTS.map((l) => (
          <button type="button" key={l.id} aria-current={layout === l.id ? 'page' : undefined} className={cx(layout === l.id && 'on')} onClick={() => setPrefs({ layout: l.id })}>{tr(l.fr, l.en)}</button>
        ))}
      </nav>
      <Clock />
      <Live />
      <div className="top-meters" title="Master">
        <Meter horizontal get={(e) => e.masterPeak[0]} />
        <Meter horizontal get={(e) => e.masterPeak[1]} />
      </div>
      <span className="grow" />
      <Hud />
      <button type="button" className="icon" aria-label={tr('Fenêtre des visuels', 'Visuals window')} title={tr('Fenêtre des visuels', 'Visuals window')} onClick={() => void openVisuals()}><MonitorPlay size={16} /></button>
      <button type="button" className="icon" aria-label={tr('Palette de commandes', 'Command palette')} title="Ctrl K" onClick={() => useOverlay.setState({ palette: true })}><Command size={16} /></button>
      <button type="button" className="icon" data-testid="day" aria-label={day ? tr('Passer en mode nuit', 'Night mode') : tr('Passer en mode jour', 'Day mode')} aria-pressed={day} onClick={toggleDay}>{day ? <Moon size={16} /> : <Sun size={16} />}</button>
      <button type="button" className="icon" data-testid="settings" aria-label={tr('Réglages', 'Settings')} onClick={() => openSettings()}><Gear size={16} /></button>
    </header>
  );
}
