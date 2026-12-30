import { Circle, Command, Crosshair, Link2, Magnet, MonitorPlay, Moon, Radio, Settings as Gear, Sun, Timer, Usb } from 'lucide-react';
import { useRef } from 'react';
import { LAYOUTS, cycleMetronome, openSettings, openVisuals, syncAll, toggleDay, toggleRecord } from '../lib/actions';
import { engineState, mixer, useEngine } from '../lib/engine';
import { beats, bytes, percent, time } from '../lib/format';
import { useFrame } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { keyLabel, keyOf } from '../lib/keys';
import { menuUnder, openMenu, prompt, useOverlay, type MenuItem } from '../lib/overlay';
import { setPrefs, usePrefs } from '../lib/prefs';
import { patchSettings, run, useApp, useSettings } from '../lib/store';
import { cx } from '../ui/controls';
import { Logo } from '../ui/Logo';
import { Meter } from '../ui/Meter';

/** Tempo général, métronome et calage de tous les decks. */
function Clock() {
  const dots = useRef<HTMLSpanElement>(null);
  const bpm = useEngine((e) => e.clockBpm);
  const met = useEngine((e) => e.metronome);
  const guide = useSettings((s) => s.controllers.guide);
  useFrame(() => {
    const b = ((Math.floor(engineState().clockBeat) % 4) + 4) % 4;
    dots.current?.setAttribute('data-beat', String(b));
  });
  const metro = tr('Métronome', 'Metronome');
  return (
    <div className="master-clock">
      <button type="button" className="clock-bpm" title={tr('Tempo général. Cliquer pour le fixer quand aucun deck ne mène', 'Master tempo. Click to set it when no deck leads')} onClick={() => {
        void prompt(tr('Tempo interne (BPM)', 'Internal tempo (BPM)'), num(bpm, 2).replace(',', '.')).then((v) => {
          const n = Number((v ?? '').replace(',', '.'));
          if (n >= 40 && n <= 300) mixer({ t: 'internalBpm', bpm: n });
        });
      }}>
        <span ref={dots} className="beat-dots" aria-hidden><i /><i /><i /><i /></span>
        <b>{num(bpm, 2)}</b>
      </button>
      <button type="button" className={cx('icon', met > 0 && 'on')} aria-label={metro} aria-pressed={met > 0} title={tr('Métronome au casque. Clic droit : l’envoyer dans la salle', 'Metronome in headphones. Right click: send it to the room')} onClick={cycleMetronome} onContextMenu={(e) => openMenu(e, [
        { label: tr('Éteint', 'Off'), checked: met === 0, run: () => mixer({ t: 'metronome', out: 'off' }) },
        { label: tr('Au casque', 'Headphones'), checked: met === 1, run: () => mixer({ t: 'metronome', out: 'phones' }) },
        { label: tr('Dans la salle', 'Main output'), checked: met === 2, run: () => mixer({ t: 'metronome', out: 'master' }) },
      ])}><Timer size={15} /></button>
      <button type="button" className={cx('icon', guide && 'on')} data-testid="guide-toggle" aria-pressed={guide} aria-label={tr('Guide de calage', 'Beatmatch guide')} title={tr('Guide de calage : flèches de tempo et de temps sur les decks et le contrôleur', 'Beatmatch guide: tempo and beat arrows on the decks and the controller')} onClick={() => void patchSettings({ controllers: { guide: !guide } })}><Crosshair size={15} /></button>
      <button type="button" className="icon" aria-label={tr('Caler tous les decks', 'Sync all decks')} title={`${tr('Caler tous les decks sur celui qui mène', 'Lock every deck to the lead one')} (${keyLabel(keyOf('syncAll'))})`} onClick={syncAll}><Link2 size={15} /></button>
    </div>
  );
}

const GRID = [0, 1 / 16, 1 / 8, 1 / 4, 1 / 2, 1];
/** Calage général : ce qu'on lance part à l'appui, ou tombe sur le cran choisi de la grille. */
function Quantize() {
  const step = useSettings((s) => s.decks.gridStep);
  // Bits 16 à 31 : samples lancés qui attendent leur cran.
  const wait = useEngine((e) => e.samplerPlaying >>> 16 !== 0);
  const own = useEngine((e) => e.decks.some((x) => x.quantize !== step > 0));
  const name = (b: number) => (b ? `${beats(b)} ${tr('temps', b === 1 ? 'beat' : 'beats')}` : 'OFF');
  return (
    <button
      type="button" className={cx('quantize', step > 0 && 'on', wait && 'wait')} data-testid="quantize" aria-haspopup="menu" aria-label={`Quantize ${name(step)}`}
      title={tr('Quantize. OFF : tout part à l’appui. Sinon, sauts, boucles et samples tombent sur la grille. Il clignote quand un son attend son cran.', 'Quantize. OFF: everything starts on press. Otherwise jumps, loops and samples land on the grid. It blinks while a sound waits for its step.')}
      onClick={(e) => menuUnder(e.currentTarget, [
        ...GRID.map((b): MenuItem => ({ label: b ? name(b) : tr('OFF, départ immédiat', 'OFF, instant start'), checked: b === step, run: () => void patchSettings({ decks: { gridStep: b } }) })),
        ...(own ? [{ sep: true, label: '' }, { label: tr('Un deck a son propre calage (aimant)', 'A deck uses its own setting (magnet)'), disabled: true }] : []),
      ])}
    ><Magnet size={14} /> <span>Quantize</span> <b>{step ? beats(step) : 'OFF'}</b></button>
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
      <button type="button" className={cx('live-btn', rec && 'rec')} data-testid="record" aria-label={rec ? tr('Arrêter l’enregistrement', 'Stop recording') : tr('Enregistrer le mix', 'Record the mix')} aria-pressed={!!rec} title={rec ? rec.name : tr('Enregistrer le mix. Clic droit : format', 'Record the mix. Right click: format')} onClick={() => void toggleRecord()} onContextMenu={(e) => {
        e.preventDefault();
        menuUnder(e.currentTarget, items());
      }}>
        <Circle size={9} fill="currentColor" strokeWidth={0} /> {rec ? time(rec.seconds) : <span>{tr('Enregistrer', 'Record')}</span>}
      </button>
      <button
        type="button" className={cx('live-btn', cast && 'air', cast?.state === 'error' && 'bad')} aria-label={tr('Diffusion en direct', 'Live broadcast')} aria-pressed={!!cast} title={cast?.message ?? (cast ? `${cast.title} · ${bytes(cast.bytes)}` : tr('Diffuser sur Icecast ou Shoutcast. Clic droit : réglages', 'Broadcast to Icecast or Shoutcast. Right click: settings'))}
        onClick={() => void run({ op: cast ? 'broadcastStop' : 'broadcastStart' })} onContextMenu={(e) => {
          e.preventDefault();
          openSettings('record');
        }}
      >
        <Radio size={14} /> {cast ? time(cast.seconds) : <span>{tr('Diffuser', 'Go live')}</span>}
      </button>
    </div>
  );
}

/** Un seul voyant pour la santé du son ; le détail est dans le menu. */
function Hud() {
  const audio = useApp((a) => a.audio);
  const cpu = useEngine((e) => e.cpu);
  const ram = useEngine((e) => e.ramMb);
  const load = useEngine((e) => Math.round(e.dspLoad * 100) / 100);
  const xruns = useEngine((e) => e.xruns);
  const size = useSettings((x) => x.audio.bufferFrames);
  // Un contrôleur prêt passe devant un appareil MIDI à configurer.
  const pad = useApp((a) => a.hardware.devices.find((d) => d.connected && d.support !== 'none') ?? a.hardware.devices.find((d) => d.connected || d.problem));
  const jobs = useApp((a) => a.jobs).filter((j) => j.state === 'running');
  const analysis = useApp((a) => a.analysis);
  const busy = analysis.pending + analysis.running;
  const warn = !!audio?.message || load > 0.7 || xruns > 0;
  // Un geste attend le prochain bloc de calcul, puis la carte joue ce bloc.
  const waited = useEngine((e) => Math.round(e.triggerMs * 10) / 10);
  const status = audio ? `${num(audio.latencyMs, 1)} ms` : tr('Pas de son', 'No audio');
  const pads = audio && waited > 0 ? `${num(waited + audio.latencyMs, 1)} ms` : '--';
  return (
    <div className="hud">
      {(busy > 0 || jobs.length > 0) && (
        <button type="button" className="hud-item busy" title={jobs[0]?.label ?? tr('Analyse des morceaux', 'Analyzing tracks')} onClick={(e) => menuUnder(e.currentTarget, [
          ...(busy ? [{ label: tr(`Analyse : ${busy} restants`, `Analysis: ${busy} left`), hint: tr('arrêter', 'stop'), run: () => void run({ op: 'analysisCancel' }) }] : []),
          ...jobs.map((j) => ({ label: `${j.label} · ${percent(j.progress)}`, hint: tr('annuler', 'cancel'), run: () => void run({ op: 'jobCancel', id: j.id }) })),
        ])}>
          <i className="spin" /> {jobs[0] ? percent(jobs[0].progress) : busy}
        </button>
      )}
      <button type="button" className={cx('hud-item', !audio && 'off', warn && 'warn')} title={tr('État du son', 'Audio status')} onClick={(e) => menuUnder(e.currentTarget, [
        { label: audio ? audio.output : tr('Aucune sortie audio', 'No audio output'), disabled: true },
        ...(audio?.message ? [{ label: audio.message, disabled: true }] : []),
        { label: tr('Buffer audio', 'Audio buffer'), hint: audio ? `${audio.bufferFrames} · ${status}` : status, run: () => openSettings('audio') },
        { label: tr('Latence pad → son', 'Pad → sound latency'), hint: pads, run: () => setPrefs({ layout: 'diag' }) },
        { label: tr('Taille du buffer', 'Buffer size'), items: [0, 64, 128, 256, 512].map((b): MenuItem => ({
          label: b ? `${b} · ${num((b / (audio?.deviceRate || 48_000)) * 1000, 1)} ms` : tr('Automatique', 'Automatic'), checked: (size ?? 0) === b, run: () => void patchSettings({ audio: { bufferFrames: b || null } }),
        })) },
        { label: tr('Charge du calcul audio', 'Audio processing load'), hint: `${num(load * 100)} %`, run: () => setPrefs({ layout: 'diag' }) },
        { label: tr('Coupures depuis le démarrage', 'Dropouts since start'), hint: num(xruns), run: () => setPrefs({ layout: 'diag' }) },
        { label: tr('Processeur et mémoire', 'CPU and memory'), hint: `${cpu} % · ${ram} ${tr('Mo', 'MB')}`, run: () => setPrefs({ layout: 'diag' }) },
        { sep: true, label: '' },
        { label: tr('Réglages audio', 'Audio settings'), run: () => openSettings('audio') },
        { label: tr('Diagnostic', 'Diagnostics'), run: () => setPrefs({ layout: 'diag' }) },
      ])}>
        <i className="hud-dot" />
        <span className="lat"><small>Buffer</small><b>{status}</b></span>
        {audio && <span className="lat" data-testid="pad-latency"><small>{tr('Pad→Son', 'Pad→Sound')}</small><b>{pads}</b></span>}
      </button>
      {pad && (
        <button type="button" className={cx('hud-item', pad.connected && pad.support !== 'none' && 'ok', pad.problem && 'warn')} onClick={() => openSettings('midi')} title={`${pad.name}${pad.problem ? `\n${pad.problem}` : pad.support === 'none' ? `\n${tr('À configurer', 'To set up')}` : ''}`}>
          <Usb size={14} />
        </button>
      )}
    </div>
  );
}

export function TopBar() {
  const layout = usePrefs((s) => s.layout);
  const day = usePrefs((s) => s.day);
  return (
    <header className="topbar">
      <div className="brand"><Logo height={25} /></div>
      <nav className="layouts" aria-label={tr('Vues', 'Views')}>
        {LAYOUTS.map((l) => (
          <button type="button" key={l.id} aria-current={layout === l.id ? 'page' : undefined} className={cx(layout === l.id && 'on')} onClick={() => setPrefs({ layout: l.id })}>{tr(l.fr, l.en)}</button>
        ))}
      </nav>
      <span className="grow" />
      <Clock />
      <Quantize />
      <span className="grow" />
      <div className="top-meters" title="Master">
        <Meter horizontal get={(e) => e.masterPeak[0]} />
        <Meter horizontal get={(e) => e.masterPeak[1]} />
      </div>
      <Live />
      <Hud />
      <div className="top-icons">
        <button type="button" className="icon" aria-label={tr('Fenêtre des visuels', 'Visuals window')} title={tr('Fenêtre des visuels', 'Visuals window')} onClick={() => void openVisuals()}><MonitorPlay size={16} /></button>
        <button type="button" className="icon" aria-label={tr('Palette de commandes', 'Command palette')} title={`${tr('Chercher une commande', 'Find a command')} (Ctrl K)`} onClick={() => useOverlay.setState({ palette: true })}><Command size={16} /></button>
        <button type="button" className="icon" data-testid="day" aria-label={day ? tr('Passer en mode nuit', 'Night mode') : tr('Passer en mode jour', 'Day mode')} title={day ? tr('Mode nuit', 'Night mode') : tr('Mode jour', 'Day mode')} aria-pressed={day} onClick={toggleDay}>{day ? <Moon size={16} /> : <Sun size={16} />}</button>
        <button type="button" className="icon" data-testid="settings" aria-label={tr('Réglages', 'Settings')} title={tr('Réglages', 'Settings')} onClick={() => openSettings()}><Gear size={16} /></button>
      </div>
    </header>
  );
}
