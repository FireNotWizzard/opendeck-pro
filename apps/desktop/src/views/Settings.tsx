import { FolderPlus, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { actions, LAYOUTS, registerSettings, type SettingsPage } from '../lib/actions';
import { deck, useDeck, useEngine } from '../lib/engine';
import { bytes, db, duration, fileName, percent, time } from '../lib/format';
import { useAsync } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { rank } from '../lib/search';
import { combo, keyLabel, keyOf, pauseKeys } from '../lib/keys';
import { askColor, confirm, fail, pick, pickSave, toast } from '../lib/overlay';
import { DEFAULTS, PALETTES, setPrefs, usePrefs } from '../lib/prefs';
import { catalog, job, patchSettings, run, useApp, useSettings, useStore } from '../lib/store';
import { call } from '../lib/transport';
import type { CrossSide, DeviceInfo, DvsMode, InSource, Mk2Config, OutSource, Settings } from '../lib/types';
import { Btn, Fader, Field, Row, Seg, Select, Switch, cx } from '../ui/controls';
import { Modal } from '../ui/overlays';
import { useCrates } from './Library';
import { MidiPage } from './Midi';
import { openWizard } from './Mk2';
import { UpdateSettings } from './Update';

const PAGES = (): { v: SettingsPage; label: string; body: () => React.ReactNode }[] => [
  { v: 'audio', label: 'Audio', body: AudioPage },
  { v: 'decks', label: 'Decks', body: DecksPage },
  { v: 'mixer', label: tr('Mixage', 'Mixer'), body: MixerPage },
  { v: 'look', label: tr('Apparence', 'Appearance'), body: LookPage },
  { v: 'keys', label: tr('Raccourcis', 'Shortcuts'), body: KeysPage },
  { v: 'library', label: tr('Bibliothèque', 'Library'), body: LibraryPage },
  { v: 'analysis', label: tr('Analyse', 'Analysis'), body: AnalysisPage },
  { v: 'stems', label: 'Stems', body: StemsPage },
  { v: 'mk2', label: 'Hercules Mk2', body: Mk2Page },
  { v: 'midi', label: 'MIDI Learn', body: MidiPage },
  { v: 'dvs', label: tr('Vinyle timecode', 'Timecode vinyl'), body: DvsPage },
  { v: 'record', label: tr('Enregistrer, diffuser', 'Record, broadcast'), body: RecordPage },
  { v: 'sync', label: tr('Cloud et Wi-Fi', 'Cloud and Wi-Fi'), body: SyncPage },
  { v: 'dmx', label: tr('Lumières', 'Lighting'), body: DmxPage },
  { v: 'about', label: tr('À propos', 'About'), body: AboutPage },
];

function SettingsModal({ first }: { first: SettingsPage }) {
  const [page, setPage] = useState(first);
  const cur = PAGES().find((p) => p.v === page);
  const Body = cur?.body ?? AudioPage;
  return (
    <Modal title={tr('Réglages', 'Settings')} wide>
      <div className="settings">
        <nav role="tablist" aria-orientation="vertical" aria-label={tr('Rubriques', 'Sections')}>
          {PAGES().map((p) => <button type="button" role="tab" key={p.v} aria-selected={p.v === page} className={cx(p.v === page && 'on')} onClick={() => setPage(p.v)}>{p.label}</button>)}
        </nav>
        <div className="settings-page" role="tabpanel"><Body key={page} /></div>
      </div>
    </Modal>
  );
}
registerSettings((p) => <SettingsModal key={p} first={p} />);

/** Modifie une section des réglages : `set({ keylock: true })`. */
function useSection<K extends keyof Settings>(k: K): [Settings[K], (p: Partial<Settings[K]>) => void] {
  const v = useSettings((s) => s[k]);
  return [v, (p) => void patchSettings({ [k]: p })];
}
const seq = (n: number) => Array.from({ length: n }, (_, i) => i);
const int = (v: string, lo: number, hi: number, f: (n: number) => void) => {
  const n = Math.round(Number(v.replace(',', '.')));
  if (Number.isFinite(n)) f(Math.min(hi, Math.max(lo, n)));
};
const real = (v: string, lo: number, hi: number, f: (n: number) => void) => {
  const n = Number(v.replace(',', '.'));
  if (Number.isFinite(n)) f(Math.min(hi, Math.max(lo, n)));
};
function Slide({ label, value, min, max, reset, format, onChange }: { label: string; value: number; min: number; max: number; reset?: number; format: (v: number) => string; onChange: (v: number) => void }) {
  return <><div className="slide"><Fader horizontal value={value} min={min} max={max} reset={reset} label={label} format={format} onChange={onChange} /></div><span className="slide-value">{format(value)}</span></>;
}
async function folder(title: string): Promise<string | null> {
  return (await pick({ title, folder: true }))[0] ?? null;
}

function AudioPage() {
  const [a, set] = useSection('audio');
  const [m, setMix] = useSection('mixer');
  const st = useApp((x) => x.audio);
  const [devs, reload] = useAsync(() => call<DeviceInfo[]>({ op: 'audioDevices' }), []);
  const list = devs ?? [];
  const opts = (io: 'outputs' | 'inputs', none: string) => [{ v: '', label: none }, ...list.filter((d) => d[io] > 0).map((d) => ({ v: d.id, label: `${d.name} (${d.host}, ${d[io]} ${tr('voies', 'ch')})` }))];
  const out = list.find((d) => (a.output ? d.id === a.output : d.defaultOutput));
  const rates = out?.sampleRates.length ? out.sampleRates : [44_100, 48_000, 96_000];
  const outs: { v: string; label: string; s: OutSource }[] = [
    { v: 'none', label: tr('Rien', 'Nothing'), s: { kind: 'none' } }, { v: 'master', label: 'Master', s: { kind: 'master' } }, { v: 'booth', label: tr('Cabine', 'Booth'), s: { kind: 'booth' } }, { v: 'phones', label: tr('Casque', 'Headphones'), s: { kind: 'phones' } },
    ...seq(4).map((index) => ({ v: `deck${index}`, label: tr(`Deck ${index + 1} (table externe)`, `Deck ${index + 1} (external mixer)`), s: { kind: 'deck' as const, index } })),
  ];
  const ins: { v: string; label: string; s: InSource }[] = [
    { v: 'none', label: tr('Rien', 'Nothing'), s: { kind: 'none' } }, { v: 'mic', label: tr('Micro', 'Mic'), s: { kind: 'mic' } },
    ...seq(4).map((index) => ({ v: `dvs${index}`, label: `Timecode deck ${index + 1}`, s: { kind: 'dvs' as const, index } })),
  ];
  const key = (s: OutSource | InSource | undefined) => (!s ? 'none' : 'index' in s ? `${s.kind}${s.index}` : s.kind);
  const pair = (i: number) => tr(`Sorties ${i * 2 + 1}-${i * 2 + 2}`, `Outputs ${i * 2 + 1}-${i * 2 + 2}`);
  const pairs = Math.max(1, Math.min(8, Math.floor((st?.outputChannels ?? out?.outputs ?? 2) / 2)));
  const input = list.find((d) => d.id === a.input);
  return (
    <>
      {st && <p className="result">{st.mode === 'virtual' ? tr('Sortie virtuelle : le moteur tourne sans carte son.', 'Virtual output: the engine runs without a sound card.') : st.output} · {num(st.latencyMs, 1)} ms · {st.bufferFrames} / {num(st.deviceRate / 1000, 1)} kHz{st.message && <><br />{st.message}</>}</p>}
      <Row label={tr('Sortie principale', 'Main output')} hint={tr('Sous Linux, une sortie JACK donne la latence la plus basse, avec JACK ou PipeWire.', 'On Linux, a JACK output gives the lowest latency, with JACK or PipeWire.')}><Select label={tr('Sortie principale', 'Main output')} value={a.output ?? ''} options={opts('outputs', tr('Sortie du système', 'System default'))} onChange={(v) => set({ output: v || null })} /><Btn small onClick={reload}>{tr('Actualiser', 'Refresh')}</Btn></Row>
      <Row label={tr('Casque sur une autre carte', 'Headphones on another device')} hint={tr('Inutile si la sortie principale a au moins 4 voies.', 'Not needed if the main output has 4 or more channels.')}><Select label={tr('Casque', 'Headphones')} value={a.phones ?? ''} options={opts('outputs', tr('Même carte', 'Same device'))} onChange={(v) => set({ phones: v || null })} /></Row>
      <Row label={tr('Entrée micro et timecode', 'Mic and timecode input')}><Select label={tr('Entrée', 'Input')} value={a.input ?? ''} options={opts('inputs', tr('Aucune', 'None'))} onChange={(v) => set({ input: v || null })} /></Row>
      <Row label={tr('Fréquence', 'Sample rate')}><Select<number> label={tr('Fréquence', 'Sample rate')} value={a.sampleRate ?? 0} options={[{ v: 0, label: tr('Automatique', 'Automatic') }, ...rates.map((r) => ({ v: r, label: `${num(r / 1000, 1)} kHz` }))]} onChange={(v) => set({ sampleRate: v || null })} /></Row>
      <Row label={tr('Tampon', 'Buffer')} hint={tr('Plus petit : réaction plus vive. S’il y a des coupures, montez d’un cran.', 'Smaller: faster response. If you hear dropouts, go one step up.')}><Select<number> label={tr('Tampon', 'Buffer')} value={a.bufferFrames ?? 0} options={[{ v: 0, label: tr('Automatique', 'Automatic') }, ...[64, 128, 192, 256, 384, 512, 1024, 2048].map((b) => ({ v: b, label: `${b} (${num((b / (st?.deviceRate ?? 48_000)) * 1000, 1)} ms)` }))]} onChange={(v) => set({ bufferFrames: v || null })} /></Row>
      <h3>{tr('Affectation des sorties', 'Output routing')}</h3>
      {seq(pairs).map((i) => <Row key={i} label={pair(i)}><Select label={pair(i)} value={key(m.outputs[i])} options={outs} onChange={(v) => {
        const o = outs.find((x) => x.v === v);
        if (o) setMix({ outputs: seq(Math.max(m.outputs.length, i + 1)).map((k) => (k === i ? o.s : (m.outputs[k] ?? { kind: 'none' }))) });
      }} /></Row>)}
      {input && <h3>{tr('Affectation des entrées', 'Input routing')}</h3>}
      {input && seq(Math.max(1, Math.min(4, Math.ceil(input.inputs / 2)))).map((i) => <Row key={i} label={tr(`Entrées ${i * 2 + 1}-${i * 2 + 2}`, `Inputs ${i * 2 + 1}-${i * 2 + 2}`)}><Select label={`${tr('Entrées', 'Inputs')} ${i + 1}`} value={key(m.inputs[i])} options={ins} onChange={(v) => {
        const o = ins.find((x) => x.v === v);
        if (o) setMix({ inputs: seq(Math.max(m.inputs.length, i + 1)).map((k) => (k === i ? o.s : (m.inputs[k] ?? { kind: 'none' }))) });
      }} /></Row>)}
    </>
  );
}

function DecksPage() {
  const [d, set] = useSection('decks');
  const sides: { v: CrossSide; label: string }[] = [{ v: 'a', label: 'A' }, { v: 'thru', label: tr('Direct', 'Thru') }, { v: 'b', label: 'B' }];
  return (
    <>
      <Row label={tr('Au chargement', 'On load')}><Switch on={d.keylock} onChange={(keylock) => set({ keylock })} label={tr('Verrouiller la tonalité', 'Key lock')} /><Switch on={d.quantize} onChange={(quantize) => set({ quantize })} label={tr('Quantifier', 'Quantize')} /><Switch on={d.autoCue} onChange={(autoCue) => set({ autoCue })} label={tr('CUE sur le premier son', 'CUE at first sound')} /></Row>
      <Row label={tr('Gain automatique', 'Auto gain')} hint={tr('Égalise le volume perçu, d’après la mesure LUFS de l’analyse.', 'Evens out perceived loudness using the LUFS analysis.')}><Switch on={d.autoGain} onChange={(autoGain) => set({ autoGain })} label={tr('Actif', 'On')} /></Row>
      <Row label={tr('Protection en lecture', 'Playing deck lock')} hint={tr('Refuse de remplacer un morceau en train de jouer.', 'Refuses to replace a playing track.')}><Switch on={d.lockPlaying} onChange={(lockPlaying) => set({ lockPlaying })} label={tr('Actif', 'On')} /></Row>
      <Row label={tr('Temps de démarrage', 'Start time')} hint={tr('0 = immédiat, comme un CD.', '0 = instant, like a CD.')}><Slide label={tr('Démarrage', 'Start')} value={d.startTime} min={0} max={4} reset={0} format={(v) => `${num(v, 2)} s`} onChange={(startTime) => set({ startTime })} /></Row>
      <Row label={tr('Temps de freinage', 'Brake time')} hint={tr('Le disque ralentit à l’arrêt.', 'The record slows down when stopped.')}><Slide label={tr('Freinage', 'Brake')} value={d.brakeTime} min={0} max={6} reset={0} format={(v) => `${num(v, 2)} s`} onChange={(brakeTime) => set({ brakeTime })} /></Row>
      {seq(4).map((i) => (
        <Row key={i} label={`Deck ${i + 1}`}>
          <Select label={tr(`Course du tempo, deck ${i + 1}`, `Tempo range, deck ${i + 1}`)} value={d.pitchRange[i as 0]} options={[4, 6, 8, 10, 16, 25, 50, 100].map((r) => ({ v: r, label: `± ${r} %` }))} onChange={(r) => {
            const n: typeof d.pitchRange = [...d.pitchRange];
            n[i as 0] = r;
            set({ pitchRange: n });
          }} />
          <Seg<CrossSide> label={tr('Côté du crossfader', 'Crossfader side')} value={d.assign[i] ?? 'thru'} options={sides} onChange={(v) => set({ assign: d.assign.map((x, k) => (k === i ? v : x)) })} />
        </Row>
      ))}
    </>
  );
}

function MixerPage() {
  const [m, set] = useSection('mixer');
  return (
    <>
      <Row label={tr('Courbe du crossfader', 'Crossfader curve')} hint={tr('Douce pour mixer, franche pour scratcher.', 'Smooth for mixing, sharp for scratching.')}><Slide label={tr('Courbe', 'Curve')} value={m.curve} min={0} max={1} reset={0} format={percent} onChange={(curve) => set({ curve })} /></Row>
      <Row label={tr('Niveau master', 'Master level')}><Slide label="Master" value={m.masterDb} min={-40} max={12} reset={0} format={(v) => db(v)} onChange={(masterDb) => set({ masterDb })} /></Row>
      <Row label={tr('Niveau cabine', 'Booth level')}><Slide label={tr('Cabine', 'Booth')} value={m.boothDb} min={-60} max={12} reset={0} format={(v) => db(v)} onChange={(boothDb) => set({ boothDb })} /></Row>
      <Row label={tr('Plafond du limiteur', 'Limiter ceiling')} hint={tr('Le son ne dépasse jamais ce niveau.', 'Output never goes above this level.')}><Slide label={tr('Plafond', 'Ceiling')} value={m.ceilingDb} min={-6} max={0} reset={-0.3} format={(v) => db(v)} onChange={(ceilingDb) => set({ ceilingDb })} /></Row>
      <Row label={tr('Maximiseur', 'Maximizer')} hint={tr('Pousse le son dans le limiteur : plus fort, moins dynamique.', 'Pushes sound into the limiter: louder, less dynamic.')}><Slide label={tr('Maximiseur', 'Maximizer')} value={m.maximizerDb} min={0} max={12} reset={0} format={(v) => db(v)} onChange={(maximizerDb) => set({ maximizerDb })} /></Row>
      <Row label="Talkover" hint={tr('Baisse de la musique quand vous parlez.', 'How much music drops when you talk.')}><Slide label="Talkover" value={m.talkoverDb} min={-40} max={0} reset={-12} format={(v) => db(v, 0)} onChange={(talkoverDb) => set({ talkoverDb })} /></Row>
    </>
  );
}

function LookPage() {
  const p = usePrefs();
  const lang = useSettings((s) => s.lang);
  return (
    <>
      <Row label={tr('Langue', 'Language')}><Seg<'fr' | 'en'> label={tr('Langue', 'Language')} value={lang} options={[{ v: 'fr', label: 'Français' }, { v: 'en', label: 'English' }]} onChange={(v) => void patchSettings({ lang: v })} /></Row>
      <Row label={tr('Luminosité', 'Theme')} hint={tr('Le mode jour garde l’écran lisible en plein soleil.', 'Day mode stays readable in sunlight.')}><Seg<string> label={tr('Luminosité', 'Theme')} value={p.day ? 'day' : 'night'} options={[{ v: 'night', label: tr('Nuit', 'Night') }, { v: 'day', label: tr('Jour', 'Day') }]} onChange={(v) => setPrefs({ day: v === 'day' })} /></Row>
      <Row label={tr('Couleurs des decks', 'Deck colours')}>
        {(Object.keys(PALETTES) as (keyof typeof PALETTES)[]).map((k) => <button type="button" key={k} className={cx('swatches', PALETTES[k].colors.every((c, i) => c === p.colors[i as 0]) && 'on')} onClick={() => setPrefs({ colors: [...PALETTES[k].colors] })}>{PALETTES[k].colors.map((c) => <i key={c} style={{ background: c }} />)}{tr(PALETTES[k].fr, PALETTES[k].en)}</button>)}
      </Row>
      <Row label={tr('Couleur par deck', 'Per-deck colour')}>{p.colors.map((c, i) => <button type="button" key={i} className="swatches" aria-label={`Deck ${i + 1}`} onClick={() => void askColor(`Deck ${i + 1}`, c).then((v) => {
        if (!v) return;
        const n: typeof p.colors = [...p.colors];
        n[i as 0] = v;
        setPrefs({ colors: n });
      })}><i style={{ background: c }} />{i + 1}</button>)}</Row>
      <Row label={tr('Vue au démarrage', 'View')}><Select label={tr('Vue', 'View')} value={p.layout} options={LAYOUTS.map((l) => ({ v: l.id, label: tr(l.fr, l.en) }))} onChange={(layout) => setPrefs({ layout })} /></Row>
      <Row label={tr('Formes d’onde', 'Waveforms')}><Switch on={p.vertical} onChange={(vertical) => setPrefs({ vertical })} label={tr('Verticales', 'Vertical')} /><Switch on={p.bands} onChange={(bands) => setPrefs({ bands })} label={tr('Bandes superposées', 'Overlaid bands')} /><Switch on={p.eqWave} onChange={(eqWave) => setPrefs({ eqWave })} label={tr('Suivent l’égaliseur', 'Follow the EQ')} /></Row>
      <Row label={tr('Tonalité', 'Key notation')}><Seg<'camelot' | 'musical'> label={tr('Tonalité', 'Key')} value={p.keyNotation} options={[{ v: 'camelot', label: '8A' }, { v: 'musical', label: tr('La m', 'Am') }]} onChange={(keyNotation) => setPrefs({ keyNotation })} /></Row>
      <Row label={tr('Mode Laptop', 'Laptop mode')} hint={tr('Affiche la touche du clavier sur chaque bouton : pour mixer sans contrôleur.', 'Shows the keyboard key on every button, to mix without a controller.')}><Switch on={p.laptop} onChange={(laptop) => setPrefs({ laptop })} label={tr('Actif', 'On')} /></Row>
      <div className="actions"><Btn onClick={() => {
        const { welcomed: _w, keys: _k, updates: _u, ...rest } = DEFAULTS;
        setPrefs(structuredClone(rest));
      }}>{tr('Rétablir l’apparence d’origine', 'Reset appearance')}</Btn></div>
    </>
  );
}

function KeysPage() {
  const custom = usePrefs((s) => s.keys);
  const [text, setText] = useState('');
  const [wait, setWait] = useState<string | null>(null);
  const list = actions();
  const assign = (id: string, key: string) => {
    const owner = key ? list.find((a) => a.id !== id && keyOf(a.id) === key) : undefined;
    // Une touche ne sert qu'une fonction : l'ancienne la perd, et on le dit.
    const next = [...custom.filter(([i]) => i !== id && i !== owner?.id), [id, key] as [string, string], ...(owner ? [[owner.id, ''] as [string, string]] : [])];
    setPrefs({ keys: next });
    if (owner) toast('info', tr(`« ${owner.label} » n’a plus de raccourci`, `“${owner.label}” no longer has a shortcut`));
  };
  useEffect(() => {
    if (!wait) return;
    pauseKeys(true);
    const on = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.key === 'Escape') return setWait(null);
      const k = combo(e);
      if (!k) return;
      assign(wait, k);
      setWait(null);
    };
    window.addEventListener('keydown', on, true);
    return () => {
      window.removeEventListener('keydown', on, true);
      pauseKeys(false);
    };
    // `assign` ne dépend que de `custom`, qui ne bouge pas pendant l'attente d'une touche.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wait]);
  const shown = list.filter((a) => rank(`${a.group} ${a.label}`, text) > 0);
  return (
    <>
      <div className="line"><input className="field grow" type="search" placeholder={tr('Chercher une action', 'Find an action')} value={text} onChange={(e) => setText(e.target.value)} /><Btn small disabled={!custom.length} onClick={() => setPrefs({ keys: [] })}>{tr('Tout rétablir', 'Reset all')}</Btn></div>
      <div className="keys">
        {shown.map((a, i) => (
          <div key={a.id}>
            {a.group !== shown[i - 1]?.group && <h3>{a.group}</h3>}
            <div className="key-row">
              <span className="grow">{a.label}</span>
              <button type="button" className={cx('key-cap', wait === a.id && 'on')} onClick={() => setWait(wait === a.id ? null : a.id)}>{wait === a.id ? tr('Appuyez…', 'Press…') : keyLabel(keyOf(a.id)) || '+'}</button>
              <button type="button" className="icon tiny" disabled={!keyOf(a.id)} aria-label={tr('Retirer le raccourci', 'Remove shortcut')} onClick={() => assign(a.id, '')}><X size={12} /></button>
            </div>
          </div>
        ))}
      </div>
    </>
  );
}

function LibraryPage() {
  const [l, set] = useSection('library');
  return (
    <>
      <Row label={tr('Dossiers surveillés', 'Watched folders')} hint={tr('Tout morceau déposé dedans est ajouté tout seul.', 'Any track dropped there is added automatically.')}>
        <div className="folders">{l.watch.map((w) => <span key={w} className="folder"><span className="path">{w}</span><button type="button" className="icon tiny" aria-label={tr('Ne plus surveiller', 'Stop watching')} onClick={() => set({ watch: l.watch.filter((x) => x !== w) })}><X size={12} /></button></span>)}
          <Btn small onClick={() => void folder(tr('Dossier à surveiller', 'Folder to watch')).then((f) => (f && !l.watch.includes(f) ? set({ watch: [...l.watch, f] }) : null))}><FolderPlus size={13} /> {tr('Ajouter', 'Add')}</Btn></div>
      </Row>
      <Row label={tr('Modèle de rangement', 'Organize template')} hint={tr('Champs : {genre} {annee} {artiste} {titre} {album} {label} {bpm} {tonalite} {energie}', 'Fields: {genre} {year} {artist} {title} {album} {label} {bpm} {key} {energy}')}><Field label={tr('Modèle', 'Template')} width={340} value={l.template} onCommit={(template) => set({ template })} /></Row>
      <Row label={tr('Dossier de rangement', 'Organize folder')}><span className="path grow">{l.organizeRoot ?? tr('non choisi', 'not set')}</span><Btn small onClick={() => void folder(tr('Dossier de rangement', 'Organize folder')).then((f) => (f ? set({ organizeRoot: f }) : null))}>{tr('Choisir', 'Choose')}</Btn></Row>
      <Row label={tr('Rangement automatique', 'Auto-organize')} hint={tr('Déplace les nouveaux fichiers des dossiers surveillés. Chaque lot peut être annulé.', 'Moves new files from watched folders. Every batch can be undone.')}><Switch on={l.organizeNew} disabled={!l.organizeRoot} onChange={(organizeNew) => set({ organizeNew })} label={tr('Actif', 'On')} /></Row>
      <Row label={tr('Sauvegardes gardées', 'Backups kept')} hint={tr('La base est copiée au démarrage, les plus anciennes sont retirées.', 'The database is copied at startup, oldest copies are removed.')}><Field type="number" min={1} max={60} width={70} label={tr('Sauvegardes', 'Backups')} value={l.backups} onCommit={(v) => int(v, 1, 60, (backups) => set({ backups }))} /><Btn small onClick={() => void call<string>({ op: 'backup' }).then((p) => toast('success', tr(`Sauvegarde créée : ${fileName(p)}`, `Backup created: ${fileName(p)}`))).catch(fail)}>{tr('Sauvegarder maintenant', 'Back up now')}</Btn></Row>
      <Row label={tr('Historique gardé', 'History kept')}><Field type="number" min={1} max={5000} width={80} label={tr('Soirées', 'Sessions')} value={l.sessions} onCommit={(v) => int(v, 1, 5000, (sessions) => set({ sessions }))} /> {tr('soirées', 'sessions')}</Row>
    </>
  );
}

function AnalysisPage() {
  const [l, set] = useSection('library');
  const n = useApp((a) => a.analysis.pending + a.analysis.running);
  const [f] = useAsync(() => call<{ stats: { tracks: number; analyzed: number } }>({ op: 'facets' }), [n === 0]);
  return (
    <>
      <Row label={tr('Nouveaux morceaux', 'New tracks')}><Switch on={l.analyzeNew} onChange={(analyzeNew) => set({ analyzeNew })} label={tr('Analyser dès l’ajout', 'Analyze when added')} /></Row>
      <Row label={tr('En temps mort', 'When idle')} hint={tr('Analyse le reste quand aucun deck ne joue, la nuit par exemple.', 'Analyzes the rest while no deck is playing, overnight for example.')}><Switch on={l.analyzeIdle} onChange={(analyzeIdle) => set({ analyzeIdle })} label={tr('Actif', 'On')} /></Row>
      <Row label={tr('Morceaux à la fois', 'Tracks at once')} hint={tr('0 = selon le processeur. L’analyse ralentit d’elle-même pendant que vous jouez.', '0 = based on your CPU. Analysis slows down by itself while you play.')}><Field type="number" min={0} max={32} width={70} label={tr('Tâches', 'Workers')} value={l.workers} onCommit={(v) => int(v, 0, 32, (workers) => set({ workers }))} /></Row>
      <Row label={tr('Tempo attendu', 'Expected tempo')} hint={tr('Évite les 70 lus 140. 60-120 pour le hip-hop, 90-180 pour la drum and bass.', 'Avoids 70 read as 140. 60-120 for hip-hop, 90-180 for drum and bass.')}>
        <Field type="number" min={40} max={200} width={70} label={tr('Minimum', 'Minimum')} value={l.tempo.minBpm} onCommit={(v) => real(v, 40, 200, (minBpm) => set({ tempo: { ...l.tempo, minBpm } }))} /> {tr('à', 'to')} <Field type="number" min={60} max={300} width={70} label={tr('Maximum', 'Maximum')} value={l.tempo.maxBpm} onCommit={(v) => real(v, 60, 300, (maxBpm) => set({ tempo: { ...l.tempo, maxBpm } }))} /> BPM
      </Row>
      <Row label={tr('Grille souple', 'Flexible grid')} hint={tr('Suit les batteurs humains et les changements de tempo.', 'Follows human drummers and tempo changes.')}><Switch on={l.tempo.flexible} onChange={(flexible) => set({ tempo: { ...l.tempo, flexible } })} label={tr('Active', 'On')} /></Row>
      <Row label={tr('Avancement', 'Progress')}>{n ? <><span>{tr(`${n} restants`, `${n} left`)}</span><Btn small onClick={() => void run({ op: 'analysisCancel' })}>{tr('Arrêter', 'Stop')}</Btn></> : <><span>{f ? tr(`${f.stats.analyzed} analysés sur ${f.stats.tracks}`, `${f.stats.analyzed} of ${f.stats.tracks} analyzed`) : ''}</span><Btn small onClick={() => void call<number>({ op: 'analyzeAll' }).then((k) => toast('info', k ? tr(`${k} morceaux en file`, `${k} tracks queued`) : tr('Tout est déjà analysé', 'Everything is analyzed'))).catch(fail)}>{tr('Analyser ce qui manque', 'Analyze what is missing')}</Btn></>}</Row>
    </>
  );
}

interface StemsInfo {
  models: { id: string; name: string; description: string; license: string; size: number; installed: boolean; needsRuntime: boolean }[];
  runtimes: { id: string; name: string; size: number; installed: boolean }[];
  active: string;
  fallback: boolean;
  cacheBytes: number;
}
function StemsPage() {
  const [s, set] = useSection('stems');
  const jobs = useApp((a) => a.jobs).filter((j) => j.kind === 'model' && j.state === 'running');
  const [info, reload] = useAsync(() => call<StemsInfo>({ op: 'stemsInfo' }), [s, jobs.length]);
  const install = async (model: string, name: string) => {
    try {
      await job({ op: 'stemsInstall', model });
      set({ model });
      toast('success', tr(`${name} installé et choisi`, `${name} installed and selected`));
    } catch (e) {
      fail(e);
    }
    reload();
  };
  if (!info) return null;
  return (
    <>
      <p className="lead">{tr('La séparation se fait entièrement sur votre ordinateur. Un modèle ne se télécharge que si vous le demandez, et son empreinte SHA-256 est vérifiée avant usage.', 'Separation runs entirely on your computer. A model is only downloaded when you ask for it, and its SHA-256 is checked before use.')}</p>
      {info.fallback && <p className="result">{tr('Le modèle choisi n’est pas utilisable pour l’instant : le séparateur léger prend le relais.', 'The chosen model cannot be used right now: the light separator takes over.')}</p>}
      {info.models.map((m) => (
        <div key={m.id} className={cx('model', s.model === m.id && 'on')}>
          <span className="grow"><b>{m.name}</b> {info.active === m.id && <span className="chip">{tr('utilisé', 'in use')}</span>}<small>{m.description}<br />{m.license}{m.size > 0 && ` · ${bytes(m.size)}`}</small></span>
          {m.installed && s.model !== m.id && <Btn small onClick={() => set({ model: m.id })}>{tr('Choisir', 'Use')}</Btn>}
          {!m.installed && <Btn small disabled={jobs.length > 0} onClick={() => void install(m.id, m.name)}>{jobs[0] ? percent(jobs[0].progress) : tr('Installer', 'Install')}</Btn>}
          {m.installed && m.size > 0 && <Btn small onClick={() => void run({ op: 'stemsRemove', model: m.id }).then(reload)}>{tr('Retirer', 'Remove')}</Btn>}
        </div>
      ))}
      <h3>{tr('Calcul', 'Computing')}</h3>
      <Row label={tr('Moteur', 'Backend')} hint={tr('CUDA demande une carte NVIDIA et ses pilotes. En cas d’échec, le calcul repasse sur le processeur.', 'CUDA needs an NVIDIA card and drivers. If it fails, processing falls back to the CPU.')}><Select<Settings['stems']['provider']> label={tr('Moteur', 'Backend')} value={s.provider} options={[{ v: 'auto', label: tr('Automatique', 'Automatic') }, { v: 'cpu', label: tr('Processeur', 'CPU') }, { v: 'cuda', label: 'CUDA (NVIDIA)' }, { v: 'directml', label: 'DirectML (Windows)' }, { v: 'coreml', label: 'CoreML (macOS)' }]} onChange={(provider) => set({ provider })} /></Row>
      {info.runtimes.length > 0 && <Row label="ONNX Runtime"><Select label="ONNX Runtime" value={s.runtime} options={info.runtimes.map((r) => ({ v: r.id, label: `${r.name} (${bytes(r.size)})${r.installed ? ` ✓` : ''}` }))} onChange={(runtime) => set({ runtime })} /></Row>}
      <Row label={tr('Bibliothèque ONNX personnelle', 'Custom ONNX library')} hint={tr('Facultatif : votre propre onnxruntime, pour CUDA par exemple.', 'Optional: your own onnxruntime, for CUDA for example.')}><Field label="ONNX" width={330} value={s.library ?? ''} onCommit={(v) => set({ library: v.trim() || null })} /></Row>
      <Row label={tr('Cœurs utilisés', 'CPU threads')} hint={tr('0 = automatique', '0 = automatic')}><Field type="number" min={0} max={64} width={70} label={tr('Cœurs', 'Threads')} value={s.threads} onCommit={(v) => int(v, 0, 64, (threads) => set({ threads }))} /></Row>
      <Row label={tr('Séparer au chargement', 'Separate on load')}><Switch on={s.auto} onChange={(auto) => set({ auto })} label={tr('Actif', 'On')} /></Row>
      <Row label={tr('Cache', 'Cache')} hint={tr('Les stems déjà calculés sont gardés, les moins utilisés partent en premier.', 'Computed stems are kept, least used are removed first.')}><Field type="number" min={0} max={1000000} step={512} width={90} label={tr('Cache', 'Cache')} value={s.cacheMb} onCommit={(v) => int(v, 0, 1_000_000, (cacheMb) => set({ cacheMb }))} /> {tr('Mo', 'MB')} <small>{tr(`${bytes(info.cacheBytes)} utilisés`, `${bytes(info.cacheBytes)} used`)}</small><Btn small disabled={!info.cacheBytes} onClick={() => void run({ op: 'stemsPurge' }).then(reload)}>{tr('Vider', 'Clear')}</Btn></Row>
    </>
  );
}

function Mk2Page() {
  const [m, set] = useSection('mk2');
  const devices = useApp((a) => a.hardware.devices);
  const dev = devices.find((d) => /mk2|hercules/i.test(d.name));
  const n = (k: keyof Mk2Config, label: string, hint: string, min: number, max: number, step = 1) => (
    <Row label={label} hint={hint}><Field type="number" min={min} max={max} step={step} width={90} label={label} value={m[k] as number} onCommit={(v) => real(v, min, max, (x) => set({ [k]: x }))} /></Row>
  );
  const win = navigator.userAgent.includes('Windows');
  const mac = navigator.userAgent.includes('Mac');
  return (
    <>
      <p className="result">{dev ? `${dev.name} · ${dev.transport === 'simulator' ? tr('virtuel', 'virtual') : dev.transport.toUpperCase()} · ${dev.problem ?? (dev.connected ? tr('connecté', 'connected') : tr('débranché', 'disconnected'))}` : tr('Mk2 non détecté.', 'Mk2 not detected.')}</p>
      <div className="line"><Btn className="primary" onClick={openWizard}>{tr('Tester et calibrer', 'Test and calibrate')}</Btn></div>
      <h3>{tr('Branchement', 'Setup')}</h3>
      <div className="guide">
        {!mac && !win && <p><b>Linux.</b> {tr('Le Mk2 est lu directement en USB, sans pilote. Une seule fois, donnez l’accès à votre compte avec le script fourni, puis rebranchez :', 'The Mk2 is read directly over USB, no driver needed. Once, grant access to your account with the included script, then plug it back in:')} <code>sudo deploy/linux/install-udev.sh</code></p>}
        {(win || (!mac && !win)) && <p><b>Windows 10 et 11.</b> {tr('Installez le paquet HDJCSeries du site d’Hercules (support.hercules.com, page DJ Console MK2), redémarrez, puis branchez le Mk2 sans concentrateur USB. Il apparaît alors comme port MIDI et OpenDeck Pro le reconnaît seul. Si plus rien ne répond après une mise à jour de Windows 11 de 2026 alors que le son marche encore, le nouveau service MIDI de Windows est en cause : c’est signalé sur le forum d’Hercules, sans correctif officiel connu.', 'Install the HDJCSeries package from the Hercules website (support.hercules.com, DJ Console MK2 page), restart, then plug in the Mk2 without a USB hub. It then shows up as a MIDI port and OpenDeck Pro detects it. If nothing responds after a 2026 Windows 11 update while audio still works, the new Windows MIDI service is the cause: it is reported on the Hercules forum, with no known official fix.')}</p>}
        {(mac || !win) && <p><b>macOS.</b> {tr('Installez le paquet HDJCSeries MAC du même site ; le Mk2 devient un port MIDI.', 'Install the HDJCSeries MAC package from the same site; the Mk2 becomes a MIDI port.')}</p>}
      </div>
      <h3>{tr('Commandes', 'Controls')}</h3>
      <dl className="mk-help">
        <dt>Source A, Source B</dt><dd>{tr('Shift, à maintenir', 'Shift, hold')}</dd>
        <dt>Mode</dt><dd>{tr('Rôle des boutons 1 à 3 : effets, hot cues, boucles, coupures', 'Role of buttons 1 to 3: effects, hot cues, loops, kills')}</dd>
        <dt>Master Tempo</dt><dd>{tr('Appui : tonalité verrouillée. Appui long : jogs en mode vinyle', 'Press: key lock. Long press: jogs in vinyl mode')}</dd>
        <dt>{tr('Shift + aigu', 'Shift + high')}</dt><dd>{tr('Filtre du deck', 'Deck filter')}</dd>
      </dl>
      <h3>{tr('Réglage fin', 'Fine tuning')}</h3>
      {n('jogTicks', tr('Crans par tour de jog', 'Jog ticks per turn'), tr('Mesuré par l’assistant', 'Measured by the assistant'), 8, 4096)}
      {n('jogSensitivity', tr('Sensibilité des jogs', 'Jog sensitivity'), '0,1 – 10', 0.1, 10, 0.1)}
      {n('jogInertia', tr('Inertie des jogs', 'Jog inertia'), tr('0 = aucune', '0 = none'), 0, 1, 0.05)}
      {n('scratchReleaseMs', tr('Fin du scratch', 'Scratch release'), tr('Millisecondes sans mouvement', 'Milliseconds without movement'), 10, 1000)}
      {n('pitchTicks', tr('Crans par tour de pitch', 'Pitch ticks per turn'), tr('Mesuré par l’assistant', 'Measured by the assistant'), 4, 4096)}
      {n('beatJump', tr('Saut Précédent / Suivant', 'Previous / Next jump'), tr('En temps', 'In beats'), 1, 64)}
      {n('autoLoop', tr('Boucle automatique', 'Auto loop'), tr('En temps', 'In beats'), 0.25, 64, 0.25)}
      {n('longPressMs', tr('Appui long', 'Long press'), tr('Millisecondes', 'Milliseconds'), 200, 2000)}
      <Row label="Crossfader"><Switch on={m.crossfaderReverse} onChange={(crossfaderReverse) => set({ crossfaderReverse })} label={tr('Inversé (hamster)', 'Reversed (hamster)')} /></Row>
      <Row label={tr('Reprise douce', 'Soft takeover')} hint={tr('Un potentiomètre n’agit qu’après avoir rejoint la valeur affichée.', 'A knob only acts once it reaches the displayed value.')}><Switch on={m.softTakeover} onChange={(softTakeover) => set({ softTakeover })} label={tr('Active', 'On')} /></Row>
    </>
  );
}

function DvsDeck({ d }: { d: number }) {
  const mode = useDeck(d, (s) => s.dvsMode);
  const q = useDeck(d, (s) => s.dvsQuality);
  const v = useDeck(d, (s) => s.dvsSpeed);
  const input = useSettings((s) => s.mixer.inputs.some((i) => i.kind === 'dvs' && i.index === d));
  return (
    <Row label={`Deck ${d + 1}`} hint={input ? undefined : tr('Aucune entrée affectée', 'No input assigned')}>
      <Seg<DvsMode> label={`Deck ${d + 1}`} value={(['internal', 'relative', 'absolute'] as const)[mode] ?? 'internal'} options={[{ v: 'internal', label: tr('Interne', 'Internal') }, { v: 'relative', label: tr('Relatif', 'Relative') }, { v: 'absolute', label: tr('Absolu', 'Absolute') }]} onChange={(m) => deck(d, { t: 'setDvs', mode: m })} />
      {mode > 0 && <><div className="quality" role="meter" aria-label={tr('Qualité du signal', 'Signal quality')} aria-valuenow={Math.round(q * 100)}><i style={{ width: `${Math.min(1, q) * 100}%` }} /></div><small>{q > 0.7 ? tr('bon signal', 'good signal') : q > 0.3 ? tr('signal faible', 'weak signal') : tr('pas de signal', 'no signal')} · {num(v, 2)}×</small></>}
    </Row>
  );
}
function DvsPage() {
  const [busy, setBusy] = useState(false);
  const make = async () => {
    const path = await pickSave(tr('Timecode OpenDeck', 'OpenDeck timecode'), 'OpenDeck-timecode.wav', 'wav');
    if (!path) return;
    setBusy(true);
    await job<{ file: string }>({ op: 'dvsTimecode', path, minutes: 15 }).then((r) => toast('success', tr(`Timecode écrit : ${r.file}`, `Timecode written: ${r.file}`))).catch(fail);
    setBusy(false);
  };
  return (
    <>
      <p className="lead">{tr('Pilotez les decks avec de vraies platines : branchez-les sur les entrées de votre carte son, affectez ces entrées dans la page Audio, puis choisissez un mode ici.', 'Drive the decks from real turntables: plug them into your sound card inputs, assign those inputs on the Audio page, then choose a mode here.')}</p>
      {seq(4).map((d) => <DvsDeck key={d} d={d} />)}
      <h3>{tr('Vérifier le signal', 'Check the signal')}</h3>
      <p className="lead">{tr('Lancez la platine à 33 tours, pitch à zéro : la vitesse doit afficher 1,00×. Si elle est négative, inversez les câbles gauche et droit. Un signal faible vient souvent d’un préampli phono absent ou en trop.', 'Start the turntable at 33 rpm, pitch at zero: speed should read 1.00×. If it is negative, swap the left and right cables. A weak signal often comes from a missing or extra phono preamp.')}</p>
      <h3>{tr('Quel disque utiliser', 'Which record to use')}</h3>
      <p className="lead">{tr('Les vinyles de contrôle du commerce à porteuse de 1 kHz marchent en mode relatif. Le mode absolu, où poser le bras choisit l’endroit du morceau, utilise le timecode libre d’OpenDeck : gravez ce fichier sur un CD ou mettez-le sur une clé USB pour platine numérique.', 'Commercial control vinyl with a 1 kHz carrier works in relative mode. Absolute mode, where needle position picks the spot in the track, uses the free OpenDeck timecode: burn this file to a CD or put it on a USB stick for a digital player.')}</p>
      <Btn disabled={busy} onClick={() => void make()}>{tr('Créer le fichier timecode (WAV, 15 min)', 'Create the timecode file (WAV, 15 min)')}</Btn>
    </>
  );
}

/** Saisie d'un secret : jamais relu, seulement remplacé ou effacé. */
function Secret({ name, label }: { name: 'broadcast' | 'cloud' | 'cloud-secret-key' | 'cloud-passphrase'; label: string }) {
  const [set, reload] = useAsync(() => call<Record<string, boolean>>({ op: 'secrets' }), []);
  const [v, setV] = useState('');
  const save = (value: string) => call<boolean>({ op: 'secretSet', name, value }).then((kept) => {
    setV('');
    reload();
    if (!kept) toast('warning', tr('Trousseau du système indisponible : le mot de passe sera oublié à la fermeture.', 'System keychain unavailable: the password will be forgotten on exit.'));
  }).catch(fail);
  return (
    <Row label={label} hint={tr('Gardé dans le trousseau du système', 'Kept in the system keychain')}>
      <input className="field" type="password" autoComplete="off" aria-label={label} placeholder={set?.[name] ? '••••••••' : ''} value={v} onChange={(e) => setV(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && v && void save(v)} />
      <Btn small disabled={!v} onClick={() => void save(v)}>{tr('Enregistrer', 'Save')}</Btn>
      {set?.[name] && <Btn small onClick={() => void save('')}>{tr('Effacer', 'Clear')}</Btn>}
    </Row>
  );
}

function RecordPage() {
  const [r, set] = useSection('record');
  const [b, setB] = useSection('broadcast');
  const live = useApp((a) => a.broadcast);
  const text = (k: 'host' | 'mount' | 'user' | 'name' | 'genre', label: string, w = 220) => <Row label={label}><Field label={label} width={w} value={b[k]} onCommit={(v) => setB({ [k]: v.trim() })} /></Row>;
  const ff = catalog().ffmpeg;
  return (
    <>
      <h3>{tr('Enregistrement', 'Recording')}</h3>
      <Row label="Format" hint={ff ? undefined : tr('MP3 demande FFmpeg, absent de cet ordinateur.', 'MP3 needs FFmpeg, not found on this computer.')}><Seg<Settings['record']['format']> label="Format" value={r.format} options={(['wav', 'flac', 'ogg', 'mp3'] as const).map((f) => ({ v: f, label: f.toUpperCase() }))} onChange={(format) => set({ format })} /></Row>
      <Row label={tr('Découpage', 'Splitting')} hint={tr('Une feuille CUE et la liste des morceaux sont toujours écrites.', 'A CUE sheet and tracklist are always written.')}><Switch on={r.split} onChange={(split) => set({ split })} label={tr('Un fichier par morceau', 'One file per track')} /></Row>
      <Row label={tr('Dossier', 'Folder')}><span className="path grow">{r.dir ?? catalog().paths.recordings}</span><Btn small onClick={() => void folder(tr('Dossier des enregistrements', 'Recordings folder')).then((dir) => (dir ? set({ dir }) : null))}>{tr('Choisir', 'Choose')}</Btn>{r.dir && <Btn small onClick={() => set({ dir: null })}>{tr('Par défaut', 'Default')}</Btn>}</Row>
      <h3>{tr('Diffusion en direct', 'Live broadcast')}</h3>
      {live && <p className="result">{live.message ?? live.state} · {time(live.seconds)} · {bytes(live.bytes)}</p>}
      <Row label={tr('Serveur', 'Server')}><Seg<'icecast' | 'shoutcast'> label={tr('Type', 'Type')} value={b.protocol} options={[{ v: 'icecast', label: 'Icecast' }, { v: 'shoutcast', label: 'Shoutcast' }]} onChange={(protocol) => setB({ protocol })} /></Row>
      {text('host', tr('Adresse', 'Host'), 260)}
      <Row label="Port"><Field type="number" min={1} max={65535} width={90} label="Port" value={b.port} onCommit={(v) => int(v, 1, 65_535, (port) => setB({ port }))} /><Switch on={b.tls} onChange={(tls) => setB({ tls })} label={tr('Chiffré (TLS)', 'Encrypted (TLS)')} /></Row>
      {b.protocol === 'icecast' && text('mount', tr('Point de montage', 'Mount point'))}
      {b.protocol === 'icecast' && text('user', tr('Utilisateur', 'User'))}
      <Secret name="broadcast" label={tr('Mot de passe', 'Password')} />
      {text('name', tr('Nom de l’émission', 'Stream name'))}
      {text('genre', 'Genre')}
      <Row label={tr('Codage', 'Encoding')}><Switch on={b.mp3} disabled={!ff} onChange={(mp3) => setB({ mp3 })} label={tr('MP3 plutôt qu’Ogg Vorbis', 'MP3 instead of Ogg Vorbis')} /><Switch on={b.public} onChange={(v) => setB({ public: v })} label={tr('Annoncer dans les annuaires', 'List in directories')} /></Row>
      <div className="actions"><Btn on={!!live} onClick={() => void run({ op: live ? 'broadcastStop' : 'broadcastStart' })}>{live ? tr('Arrêter la diffusion', 'Stop broadcast') : tr('Démarrer la diffusion', 'Start broadcast')}</Btn></div>
    </>
  );
}

function SyncPage() {
  const [c, set] = useSection('cloud');
  const [p, setP] = useSection('portal');
  const portal = useApp((a) => a.portal);
  const crates = useCrates();
  const [snaps, setSnaps] = useState<string[] | null>(null);
  const [sel, setSel] = useState<number[]>([]);
  const go = async <T,>(op: { op: string; [k: string]: unknown }, ok: (r: T) => string) => {
    try {
      toast('success', ok(await job<T>(op)));
    } catch (e) {
      fail(e);
    }
  };
  const f = (k: 'url' | 'user' | 'bucket' | 'region' | 'prefix', label: string, w = 260) => <Row label={label}><Field label={label} width={w} value={c[k]} onCommit={(v) => set({ [k]: v.trim() })} /></Row>;
  return (
    <>
      <h3>{tr('Envoyer des morceaux depuis un téléphone', 'Send tracks from a phone')}</h3>
      <p className="lead">{tr('Ouvre une page sur votre réseau local, protégée par une adresse secrète qui expire. Fermée par défaut.', 'Opens a page on your local network, protected by a secret address that expires. Off by default.')}</p>
      {portal ? (
        <div className="portal"><img src={portal.qr.startsWith('data:') ? portal.qr : `data:image/svg+xml;utf8,${encodeURIComponent(portal.qr)}`} alt={tr('Code QR de la page', 'QR code of the page')} /><div><p className="path">{portal.url}</p><p>{tr(`${portal.received} fichiers reçus, fermeture dans ${duration(portal.secondsLeft)}`, `${portal.received} files received, closes in ${duration(portal.secondsLeft)}`)}</p><Btn onClick={() => void run({ op: 'portalClose' })}>{tr('Fermer', 'Close')}</Btn></div></div>
      ) : (
        <Row label={tr('Portail Wi-Fi', 'Wi-Fi portal')}><Field type="number" min={1} max={240} width={70} label={tr('Durée', 'Duration')} value={p.minutes} onCommit={(v) => int(v, 1, 240, (minutes) => setP({ minutes }))} /> min, <Field type="number" min={1} max={100000} width={80} label={tr('Taille maximale', 'Maximum size')} value={p.maxMb} onCommit={(v) => int(v, 1, 100_000, (maxMb) => setP({ maxMb }))} /> {tr('Mo par fichier', 'MB per file')}<Btn data-testid="portal-open" onClick={() => void run({ op: 'portalOpen' })}>{tr('Ouvrir', 'Open')}</Btn></Row>
      )}
      <h3>{tr('Synchronisation', 'Sync')}</h3>
      <Row label={tr('Où', 'Where')}><Select<Settings['cloud']['kind']> label={tr('Où', 'Where')} value={c.kind} options={[{ v: 'off', label: tr('Désactivée', 'Off') }, { v: 'folder', label: tr('Dossier (Nextcloud, Dropbox, disque…)', 'Folder (Nextcloud, Dropbox, drive…)') }, { v: 'webdav', label: 'WebDAV' }, { v: 's3', label: 'S3' }]} onChange={(kind) => set({ kind })} /></Row>
      {c.kind === 'folder' && <Row label={tr('Dossier', 'Folder')}><span className="path grow">{c.folder ?? tr('non choisi', 'not set')}</span><Btn small onClick={() => void folder(tr('Dossier de synchronisation', 'Sync folder')).then((x) => (x ? set({ folder: x }) : null))}>{tr('Choisir', 'Choose')}</Btn></Row>}
      {c.kind === 'webdav' && <>{f('url', tr('Adresse', 'URL'), 340)}{f('user', tr('Utilisateur', 'User'))}<Secret name="cloud" label={tr('Mot de passe', 'Password')} /></>}
      {c.kind === 's3' && <>{f('url', tr('Serveur S3', 'S3 endpoint'), 340)}{f('bucket', 'Bucket')}{f('region', tr('Région', 'Region'))}{f('prefix', tr('Préfixe', 'Prefix'))}{f('user', tr('Clé d’accès', 'Access key'))}<Secret name="cloud-secret-key" label={tr('Clé secrète', 'Secret key')} /></>}
      {c.kind !== 'off' && (
        <>
          <Row label={tr('Chiffrement', 'Encryption')} hint={tr('Tout est chiffré avant l’envoi. Sans la phrase, rien n’est récupérable.', 'Everything is encrypted before upload. Without the passphrase, nothing can be recovered.')}><Switch on={c.encrypt} onChange={(encrypt) => set({ encrypt })} label={tr('Actif', 'On')} /></Row>
          {c.encrypt && <Secret name="cloud-passphrase" label={tr('Phrase secrète', 'Passphrase')} />}
          <Row label={tr('Versions gardées', 'Versions kept')}><Field type="number" min={1} max={100} width={70} label={tr('Versions', 'Versions')} value={c.keep} onCommit={(v) => int(v, 1, 100, (keep) => set({ keep }))} /></Row>
          <div className="line wrap">
            <Btn className="primary" onClick={() => void go<{ name: string }>({ op: 'cloudPush' }, (r) => tr(`Bibliothèque envoyée : ${r.name}`, `Library uploaded: ${r.name}`))}>{tr('Envoyer la bibliothèque', 'Upload library')}</Btn>
            <Btn onClick={() => void call<string[]>({ op: 'cloudList' }).then(setSnaps).catch(fail)}>{tr('Voir les versions', 'Show versions')}</Btn>
          </div>
          {snaps && <ul className="plays">{snaps.map((s) => <li key={s}><span className="grow">{s}</span><Btn small onClick={() => void confirm(tr('Restaurer cette version ?', 'Restore this version?'), tr('Elle remplacera la bibliothèque au prochain démarrage. L’actuelle est sauvegardée avant.', 'It will replace the library at next start. The current one is backed up first.'), tr('Restaurer', 'Restore')).then((ok) => (ok ? go({ op: 'cloudRestore', name: s }, () => tr('Prêt : redémarrez OpenDeck Pro.', 'Ready: restart OpenDeck Pro.')) : null))}>{tr('Restaurer', 'Restore')}</Btn></li>)}{!snaps.length && <li>{tr('Aucune version en ligne.', 'No version online.')}</li>}</ul>}
          <h3>{tr('Fichiers musicaux', 'Music files')}</h3>
          <div className="checks">{crates.map((k) => <label className="check" key={k.id}><input type="checkbox" checked={sel.includes(k.id)} onChange={(e) => setSel(e.target.checked ? [...sel, k.id] : sel.filter((x) => x !== k.id))} />{k.name} <small>{k.count}</small></label>)}{!crates.length && <small>{tr('Créez une crate pour choisir quoi envoyer.', 'Create a crate to choose what to send.')}</small>}</div>
          <div className="line"><Btn disabled={!sel.length} onClick={() => void go<{ sent: number; kept: number }>({ op: 'cloudPushFiles', crates: sel }, (r) => tr(`${r.sent} morceaux envoyés, ${r.kept} déjà en ligne`, `${r.sent} tracks sent, ${r.kept} already online`))}>{tr('Envoyer ces crates', 'Send these crates')}</Btn><Btn onClick={() => void go<{ received: number; rejected: number }>({ op: 'cloudPullFiles' }, (r) => tr(`${r.received} morceaux reçus${r.rejected ? `, ${r.rejected} refusés` : ''}`, `${r.received} tracks received${r.rejected ? `, ${r.rejected} rejected` : ''}`))}>{tr('Récupérer ce qui manque', 'Get what is missing')}</Btn></div>
        </>
      )}
    </>
  );
}

function DmxPage() {
  const [d, set] = useSection('dmx');
  const hex = `#${d.color.map((c) => c.toString(16).padStart(2, '0')).join('')}`;
  return (
    <>
      <p className="lead">{tr('Envoie des couleurs calées sur le tempo à des projecteurs RVB, en Art-Net sur votre réseau local.', 'Sends beat-locked colours to RGB fixtures over Art-Net on your local network.')}</p>
      <Row label="Art-Net"><Switch on={d.enabled} onChange={(enabled) => set({ enabled })} label={tr('Actif', 'On')} /></Row>
      <Row label={tr('Adresse du boîtier', 'Node address')}><Field label="IP" width={150} value={d.target} onCommit={(target) => set({ target: target.trim() })} /></Row>
      <Row label={tr('Univers', 'Universe')}><Field type="number" min={0} max={32767} width={80} label={tr('Univers', 'Universe')} value={d.universe} onCommit={(v) => int(v, 0, 32_767, (universe) => set({ universe }))} /></Row>
      <Row label={tr('Animation', 'Animation')}><Seg<Settings['dmx']['mode']> label={tr('Animation', 'Animation')} value={d.mode} options={[{ v: 'beatChase', label: tr('Chenillard', 'Chase') }, { v: 'energy', label: tr('Énergie', 'Energy') }, { v: 'pulse', label: tr('Pulsation', 'Pulse') }]} onChange={(mode) => set({ mode })} /></Row>
      <Row label={tr('Couleur', 'Colour')}><button type="button" className="swatches" onClick={() => void askColor(tr('Couleur', 'Colour'), hex).then((v) => {
        const n = v ? parseInt(v.slice(1), 16) : NaN;
        if (Number.isFinite(n)) set({ color: [(n >> 16) & 255, (n >> 8) & 255, n & 255] });
      })}><i style={{ background: hex }} />{hex}</button></Row>
      <Row label={tr('Intensité', 'Brightness')}><Slide label={tr('Intensité', 'Brightness')} value={d.brightness} min={0} max={1} reset={1} format={percent} onChange={(brightness) => set({ brightness })} /></Row>
      <Row label={tr('Projecteurs', 'Fixtures')} hint={tr('Première adresse de chacun, séparées par des virgules', 'Start address of each, separated by commas')}><Field label={tr('Projecteurs', 'Fixtures')} width={260} value={d.fixtures.join(', ')} onCommit={(v) => set({ fixtures: v.split(',').map((x) => Math.round(Number(x))).filter((x) => x >= 1 && x <= 510) })} /></Row>
    </>
  );
}

function AboutPage() {
  const v = useApp((a) => a.version);
  const rate = useEngine((e) => e.sampleRate);
  const n = useStore((s) => s.catalog?.fx.length ?? 0);
  return (
    <>
      <h2>OpenDeck Pro {v}</h2>
      <p className="lead">{tr('Logiciel libre sous licence MIT. Tout se passe sur votre ordinateur : pas de compte, pas d’abonnement, aucune donnée envoyée.', 'Free software under the MIT licence. Everything happens on your computer: no account, no subscription, no data sent.')}</p>
      <dl><dt>{tr('Moteur', 'Engine')}</dt><dd>{num(rate / 1000, 1)} kHz, 32 bits {tr('flottants', 'float')}</dd><dt>{tr('Effets', 'Effects')}</dt><dd>{n}</dd><dt>FFmpeg</dt><dd>{catalog().ffmpeg ? tr('présent', 'found') : tr('absent : MP3 en sortie et vidéo indisponibles', 'missing: MP3 output and video unavailable')}</dd><dt>{tr('Contrôleurs', 'Controllers')}</dt><dd>{catalog().hardware ? tr('USB et MIDI', 'USB and MIDI') : tr('simulateur seulement', 'simulator only')}</dd></dl>
      <UpdateSettings />
      <h3>{tr('Composants', 'Components')}</h3>
      <p className="lead">Signalsmith Stretch (MIT), Symphonia (MPL-2.0), ONNX Runtime (MIT), SQLite, Tauri, cpal, midir, hidapi, React, Lucide, Barlow (OFL).</p>
      <p className="hint">{tr('Serato, Traktor, rekordbox, VirtualDJ et Hercules sont des marques de leurs propriétaires. OpenDeck Pro n’est lié à aucun d’eux.', 'Serato, Traktor, rekordbox, VirtualDJ and Hercules are trademarks of their owners. OpenDeck Pro is not affiliated with any of them.')}</p>
    </>
  );
}
