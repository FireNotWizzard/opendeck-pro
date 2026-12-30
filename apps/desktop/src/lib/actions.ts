// Toutes les actions nommées de l'interface : raccourcis, palette de commandes et boutons partagent cette liste.
import { matchShift, name as camName, parse, shift } from './camelot';
import { deck, engineState, jam, mixer, pattern, sampler } from './engine';
import { tr } from './i18n';
import { STEMS } from './names';
import { fail, openModal, pick, toast, useOverlay, audioExts, closeModal, closeMenu } from './overlay';
import { PALETTES, prefs, setPrefs, type Dock, type Layout } from './prefs';
import { appState, freeDeck, load, patchSettings, preview, run, useStore } from './store';
import { INSTRUMENTAL, VOCALS, nextListen, stemSwap, toggleOnly } from './stems';
import { call, native } from './transport';
import type { DeckCmd } from './types';
import { zoomBy } from './zoom';

export interface Action {
  id: string;
  group: string;
  label: string;
  /** Touche par défaut : `Ctrl+Shift+KeyK`, avec les codes physiques de `KeyboardEvent.code`. */
  key?: string;
  run: () => void;
  /** Présent pour les actions tenues (CUE, bend, censure). */
  release?: () => void;
  repeat?: boolean;
}

export const LAYOUTS: { id: Layout; fr: string; en: string }[] = [
  { id: 'pro', fr: '2-Deck Pro', en: '2-Deck Pro' },
  { id: 'two', fr: '2-Deck', en: '2-Deck' },
  { id: 'four', fr: '4-Deck', en: '4-Deck' },
  { id: 'pads', fr: 'Pads', en: 'Pads' },
  { id: 'stems', fr: 'Stems', en: 'Stems' },
  { id: 'prep', fr: 'Préparation', en: 'Prep' },
  { id: 'timeline', fr: 'Timeline', en: 'Timeline' },
  { id: 'diag', fr: 'Diagnostic', en: 'Diagnostics' },
];
export const DOCKS: { id: Dock; fr: string; en: string; key: string }[] = [
  { id: 'library', fr: 'Bibliothèque', en: 'Library', key: 'F1' },
  { id: 'fx', fr: 'Effets', en: 'Effects', key: 'F2' },
  { id: 'sampler', fr: 'Sampler', en: 'Sampler', key: 'F3' },
  { id: 'pattern', fr: 'Motifs', en: 'Patterns', key: 'F4' },
  { id: 'jam', fr: 'Jam', en: 'Jam', key: 'F7' },
  { id: 'assistant', fr: 'Assistant', en: 'Assistant', key: 'F5' },
  { id: 'mic', fr: 'Micro', en: 'Mic', key: 'F6' },
];

export async function importFiles(folder: boolean): Promise<void> {
  const paths = await pick(
    folder
      ? { title: tr('Ajouter un dossier', 'Add a folder'), folder: true, multiple: true }
      : { title: tr('Ajouter des morceaux', 'Add tracks'), exts: audioExts, multiple: true },
  );
  if (paths.length) await run({ op: 'import', paths });
}

export async function toggleRecord(): Promise<void> {
  if (!appState().recording) return void (await run({ op: 'recordStart' }));
  try {
    await call({ op: 'recordStop' });
  } catch (e) {
    fail(e);
  }
}
export const toggleDay = () => setPrefs({ day: !prefs().day });

export async function openVisuals(): Promise<void> {
  if (native) {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('visuals_window').catch(fail);
  } else {
    window.open('/?view=visuals', 'opendeck-visuals', 'width=1280,height=720');
  }
}

export async function fullscreen(): Promise<void> {
  if (native) {
    const { invoke } = await import('@tauri-apps/api/core');
    await invoke('toggle_fullscreen').catch(fail);
  } else if (document.fullscreenElement) await document.exitFullscreen();
  else await document.documentElement.requestFullscreen().catch(fail);
}

type SettingsPage = 'audio' | 'decks' | 'mixer' | 'look' | 'keys' | 'library' | 'analysis' | 'stems' | 'midi' | 'dvs' | 'record' | 'phone' | 'sync' | 'dmx' | 'about';
export type { SettingsPage };
// Rempli par la vue des réglages : évite une dépendance circulaire entre ce module et l'interface.
let settingsView: (p: SettingsPage) => React.ReactNode = () => null;
export const registerSettings = (f: typeof settingsView) => {
  settingsView = f;
};
export const openSettings = (p: SettingsPage = 'audio') => openModal('settings', settingsView(p));

const jump = (d: number, dir: number) => deck(d, { t: 'beatJump', beats: dir * prefs().jumpBeats });
export function toggleLoop(d: number): void {
  const s = engineState().decks[d];
  deck(d, s?.loopActive ? { t: 'loopExit' } : { t: 'autoLoop', beats: prefs().loopBeats });
}
export function hotcue(d: number, index: number, down: boolean): void {
  deck(d, { t: down ? 'hotcuePress' : 'hotcueRelease', index });
}
export const sideName = (d: number) => `Deck ${d + 1}`;

/** Deck sur lequel les autres se règlent : le meneur, sinon le premier qui joue. */
export function leaderOf(except = -1): number {
  const e = engineState();
  const ok = (i: number) => i !== except && !!appState().decks[i]?.track;
  const lead = e.decks.findIndex((s, i) => s.leader && ok(i));
  return lead >= 0 ? lead : e.decks.findIndex((s, i) => s.playing && ok(i));
}

/** Transpose le deck du plus petit écart qui l'accorde avec le meneur. */
export function matchKey(d: number, quiet = false): void {
  const say = (t: string) => {
    if (!quiet) toast('info', t);
  };
  const lead = leaderOf(d);
  const [mine, other] = [parse(appState().decks[d]?.track?.camelot), parse(appState().decks[lead]?.track?.camelot)];
  if (!mine || !other) return say(tr('Il faut deux morceaux analysés pour les accorder', 'Matching keys needs two analyzed tracks'));
  const ref = shift(other, Math.round(engineState().decks[lead]?.keyShift ?? 0));
  const semis = matchShift(mine, ref);
  deck(d, { t: 'setKeylock', on: true });
  deck(d, { t: 'setKeyShift', semitones: semis });
  say(semis ? tr(`Deck ${d + 1} transposé en ${camName(shift(mine, semis))}, accordé avec ${camName(ref)}`, `Deck ${d + 1} shifted to ${camName(shift(mine, semis))}, in key with ${camName(ref)}`) : tr('Déjà dans une tonalité compatible', 'Already in a compatible key'));
}

/** Un clic cale tempo, temps et mesure. Sur un deck déjà en Sync mais décalé, à la main ou d'un temps, il recale ; sinon il le libère. */
export function toggleSync(d: number): void {
  const s = engineState().decks[d];
  const drifted = s?.sync === 2 && s.playing && s.phase !== null && Math.abs(s.phase) > 0.03;
  if (s?.sync && !drifted) return deck(d, { t: 'setSync', mode: 'off' });
  deck(d, { t: 'setSync', mode: 'smart' });
  if (prefs().syncKey && leaderOf(d) >= 0) matchKey(d, true);
}

/** Cale d'un coup tous les decks chargés sur celui qui mène. */
export function syncAll(): void {
  const lead = leaderOf();
  const others = appState().decks.map((x, i) => (x.track && i !== lead ? i : -1)).filter((i) => i >= 0);
  if (lead < 0 || !others.length) return toast('info', tr('Lancez un morceau et chargez-en un autre : le Sync général les calera', 'Play one track and load another: Sync all will lock them'));
  for (const i of others) {
    deck(i, { t: 'setSync', mode: 'smart' });
    if (prefs().syncKey) matchKey(i, true);
  }
}
export const cycleMetronome = () => mixer({ t: 'metronome', out: engineState().metronome ? 'off' : 'phones' });

const browse = (delta: number) => window.dispatchEvent(new CustomEvent('od-browse', { detail: delta }));

function deckActions(d: number): Action[] {
  const L = d % 2 === 0;
  const main = d < 2;
  const k = (a: string, b: string) => (main ? (L ? a : b) : undefined);
  const g = sideName(d);
  const on = (id: string, label: string, key: string | undefined, cmd: DeckCmd, up?: DeckCmd): Action => ({
    id: `deck${d + 1}.${id}`,
    group: g,
    label,
    key,
    run: () => deck(d, cmd),
    ...(up ? { release: () => deck(d, up) } : {}),
  });
  const s = () => engineState().decks[d];
  const digits = L ? [1, 2, 3, 4] : [7, 8, 9, 0];
  return [
    on('play', tr('Lecture / pause', 'Play / pause'), k('KeyW', 'KeyI'), { t: 'togglePlay' }),
    on('cue', tr('CUE (tenir)', 'CUE (hold)'), k('KeyQ', 'KeyU'), { t: 'cueDown' }, { t: 'cueUp' }),
    {
      id: `deck${d + 1}.sync`, group: g, label: 'Sync', key: k('KeyE', 'KeyO'),
      run: () => toggleSync(d),
    },
    { id: `deck${d + 1}.loop`, group: g, label: tr('Boucle automatique', 'Auto loop'), key: k('KeyR', 'KeyP'), run: () => toggleLoop(d) },
    on('loopHalf', tr('Boucle / 2', 'Loop / 2'), k('KeyZ', 'KeyB'), { t: 'loopScale', factor: 0.5 }),
    on('loopDouble', tr('Boucle x 2', 'Loop x 2'), k('KeyX', 'KeyN'), { t: 'loopScale', factor: 2 }),
    on('bendDown', tr('Ralentir (tenir)', 'Bend down (hold)'), k('KeyA', 'KeyJ'), { t: 'bend', value: -0.04 }, { t: 'bend', value: 0 }),
    on('bendUp', tr('Accélérer (tenir)', 'Bend up (hold)'), k('KeyS', 'KeyK'), { t: 'bend', value: 0.04 }, { t: 'bend', value: 0 }),
    { id: `deck${d + 1}.jumpBack`, group: g, label: tr('Saut arrière', 'Beat jump back'), key: k('KeyD', 'KeyL'), run: () => jump(d, -1), repeat: true },
    { id: `deck${d + 1}.jumpFwd`, group: g, label: tr('Saut avant', 'Beat jump forward'), key: k('KeyF', 'Semicolon'), run: () => jump(d, 1), repeat: true },
    on('censor', tr('Censure (tenir)', 'Censor (hold)'), k('KeyC', 'KeyM'), { t: 'censorBegin' }, { t: 'censorEnd' }),
    on('brake', tr('Frein vinyle', 'Vinyl brake'), undefined, { t: 'spin', back: false, beats: 2 }),
    on('backspin', 'Backspin', undefined, { t: 'spin', back: true, beats: 2 }),
    ...digits.flatMap((n, i): Action[] =>
      [0, 4].map((o) => ({
        id: `deck${d + 1}.cue${i + o + 1}`, group: g, label: `Hot cue ${i + o + 1}`,
        key: main ? `${o ? 'Shift+' : ''}Digit${n}` : undefined,
        run: () => hotcue(d, i + o, true), release: () => hotcue(d, i + o, false),
      })),
    ),
    ...Array.from({ length: 8 }, (_, i): Action => ({
      id: `deck${d + 1}.cue${i + 9}`, group: g, label: `Hot cue ${i + 9}`, run: () => hotcue(d, i + 8, true), release: () => hotcue(d, i + 8, false),
    })),
    { id: `deck${d + 1}.matchKey`, group: g, label: tr('Accorder la tonalité', 'Match key'), run: () => matchKey(d) },
    { id: `deck${d + 1}.pfl`, group: g, label: tr('Écoute au casque', 'Headphone cue'), key: k('KeyT', 'KeyY'), run: () => deck(d, { t: 'cue', on: !s()?.pfl }) },
    { id: `deck${d + 1}.keylock`, group: g, label: tr('Verrouiller la tonalité', 'Key lock'), run: () => deck(d, { t: 'setKeylock', on: !s()?.keylock }) },
    { id: `deck${d + 1}.quantize`, group: g, label: tr('Quantification', 'Quantize'), run: () => deck(d, { t: 'setQuantize', on: !s()?.quantize }) },
    { id: `deck${d + 1}.slip`, group: g, label: 'Slip', run: () => deck(d, { t: 'setSlip', on: !s()?.slip }) },
    { id: `deck${d + 1}.reverse`, group: g, label: tr('Lecture inversée', 'Reverse'), run: () => deck(d, { t: 'setReverse', on: !s()?.reverse }) },
    { id: `deck${d + 1}.tempoReset`, group: g, label: tr('Tempo d’origine', 'Reset tempo'), run: () => deck(d, { t: 'setTempo', value: 0 }) },
    { id: `deck${d + 1}.stems`, group: g, label: tr('Séparer les stems', 'Separate stems'), run: () => void run({ op: 'stemsStart', deck: d }) },
    { id: `deck${d + 1}.acapella`, group: g, label: 'Acapella', run: () => toggleOnly(d, VOCALS) },
    { id: `deck${d + 1}.instrumental`, group: g, label: 'Instrumental', run: () => toggleOnly(d, INSTRUMENTAL) },
    { id: `deck${d + 1}.stemsAb`, group: g, label: tr('Comparer original et somme des stems', 'Compare original and sum of stems'), run: () => nextListen(d) },
    { id: `deck${d + 1}.eject`, group: g, label: tr('Éjecter', 'Eject'), run: () => void run({ op: 'eject', deck: d }) },
    {
      id: `deck${d + 1}.load`, group: g, label: tr('Charger la sélection', 'Load selection'), key: main ? `Shift+Arrow${L ? 'Left' : 'Right'}` : undefined,
      run: () => {
        const t = useStore.getState().selected[0];
        if (t) void load(d, t.id);
      },
    },
  ];
}

let memo: { key: string; list: Action[] } | null = null;
export function actions(): Action[] {
  const key = document.documentElement.lang;
  if (memo?.key === key) return memo.list;
  const show = tr('Affichage', 'View');
  const mix = tr('Mixage', 'Mixer');
  const lib = tr('Bibliothèque', 'Library');
  const app = tr('Application', 'Application');
  const list: Action[] = [
    { id: 'palette', group: app, label: tr('Palette de commandes', 'Command palette'), key: 'Ctrl+KeyK', run: () => useOverlay.setState((s) => ({ palette: !s.palette })) },
    ...LAYOUTS.map((l, i): Action => ({ id: `layout.${l.id}`, group: show, label: tr(`Vue ${l.fr}`, `${l.en} view`), key: `Ctrl+Digit${i + 1}`, run: () => setPrefs({ layout: l.id }) })),
    ...DOCKS.map((l): Action => ({ id: `dock.${l.id}`, group: show, label: tr(`Panneau ${l.fr}`, `${l.en} panel`), key: l.key, run: () => setPrefs({ dock: l.id }) })),
    { id: 'tall', group: show, label: tr('Grande bibliothèque', 'Large library'), key: 'Backquote', run: () => setPrefs({ tall: !prefs().tall }) },
    { id: 'day', group: show, label: tr('Mode jour / nuit', 'Day / night mode'), key: 'F8', run: toggleDay },
    { id: 'vertical', group: show, label: tr('Formes d’onde verticales', 'Vertical waveforms'), run: () => setPrefs({ vertical: !prefs().vertical }) },
    { id: 'laptop', group: show, label: tr('Mode Laptop', 'Laptop mode'), run: () => setPrefs({ laptop: !prefs().laptop }) },
    { id: 'zoomIn', group: show, label: tr('Zoom avant', 'Zoom in'), key: 'Equal', run: () => zoomBy(1), repeat: true },
    { id: 'zoomOut', group: show, label: tr('Zoom arrière', 'Zoom out'), key: 'Minus', run: () => zoomBy(-1), repeat: true },
    { id: 'fullscreen', group: show, label: tr('Plein écran', 'Full screen'), key: 'F11', run: () => void fullscreen() },
    { id: 'visuals', group: show, label: tr('Fenêtre des visuels', 'Visuals window'), run: () => void openVisuals() },
    ...(Object.keys(PALETTES) as (keyof typeof PALETTES)[]).map((p): Action => ({
      id: `colors.${p}`, group: show, label: tr(`Couleurs ${PALETTES[p].fr}`, `${PALETTES[p].en} colours`), run: () => setPrefs({ colors: [...PALETTES[p].colors] }),
    })),
    ...[0, 1, 2, 3].flatMap(deckActions),
    { id: 'cross.left', group: mix, label: tr('Crossfader à gauche', 'Crossfader left'), key: 'KeyG', run: () => mixer({ t: 'crossfader', value: Math.max(-1, engineState().crossfader - 0.1) }), repeat: true },
    { id: 'cross.right', group: mix, label: tr('Crossfader à droite', 'Crossfader right'), key: 'KeyH', run: () => mixer({ t: 'crossfader', value: Math.min(1, engineState().crossfader + 0.1) }), repeat: true },
    { id: 'cross.center', group: mix, label: tr('Crossfader au centre', 'Centre crossfader'), key: 'KeyV', run: () => mixer({ t: 'crossfader', value: 0 }) },
    { id: 'syncAll', group: mix, label: tr('Caler tous les decks', 'Sync all decks'), key: 'Ctrl+KeyE', run: syncAll },
    ...STEMS().slice(0, 4).map((n, i): Action => ({ id: `stemSwap${i + 1}`, group: mix, label: `StemSwap 1 / 2 : ${n}`, run: () => stemSwap(0, 1, i) })),
    { id: 'metronome', group: mix, label: tr('Métronome au casque', 'Metronome in headphones'), run: cycleMetronome },
    { id: 'jamOff', group: mix, label: tr('Couper le synthé Jam', 'Silence the Jam synth'), run: () => jam({ t: 'allOff' }) },
    { id: 'mic', group: mix, label: tr('Micro', 'Microphone'), run: () => mixer({ t: 'micOn', on: !engineState().micOn }) },
    { id: 'talkover', group: mix, label: 'Talkover', run: () => mixer({ t: 'talkover', on: !engineState().talkover, depthDb: appState().settings.mixer.talkoverDb }) },
    { id: 'record', group: mix, label: tr('Enregistrer le mix', 'Record mix'), key: 'F9', run: () => void toggleRecord() },
    { id: 'automix', group: mix, label: 'Automix', key: 'F10', run: () => void run({ op: 'automixSet', on: !appState().automix.on }) },
    { id: 'automixSkip', group: mix, label: tr('Automix : passer au suivant', 'Automix: skip'), run: () => void run({ op: 'automixSkip' }) },
    { id: 'pattern', group: mix, label: tr('Motif rythmique', 'Drum pattern'), run: () => pattern({ t: 'run', on: !engineState().patternRunning }) },
    { id: 'samplerStop', group: mix, label: tr('Arrêter les samples', 'Stop samples'), run: () => sampler({ t: 'stopAll' }) },
    { id: 'search', group: lib, label: tr('Rechercher un morceau', 'Search tracks'), key: 'Ctrl+KeyF', run: () => {
      setPrefs({ dock: 'library' });
      setTimeout(() => document.querySelector<HTMLInputElement>('[data-search]')?.select(), 30);
    } },
    { id: 'browse.down', group: lib, label: tr('Ligne suivante', 'Next row'), key: 'ArrowDown', run: () => browse(1), repeat: true },
    { id: 'browse.up', group: lib, label: tr('Ligne précédente', 'Previous row'), key: 'ArrowUp', run: () => browse(-1), repeat: true },
    { id: 'loadFree', group: lib, label: tr('Charger sur un deck libre', 'Load to a free deck'), key: 'Enter', run: () => {
      const t = useStore.getState().selected[0];
      if (t) void load(freeDeck(), t.id);
    } },
    { id: 'preview', group: lib, label: tr('Pré-écouter la sélection', 'Preview selection'), key: 'Space', run: () => {
      const t = useStore.getState().selected[0];
      if (t) void preview(t.id, t.duration * 0.3);
    } },
    { id: 'import', group: lib, label: tr('Ajouter des morceaux', 'Add tracks'), key: 'Ctrl+KeyO', run: () => void importFiles(false) },
    { id: 'importFolder', group: lib, label: tr('Ajouter un dossier', 'Add a folder'), key: 'Ctrl+Shift+KeyO', run: () => void importFiles(true) },
    { id: 'analyzeAll', group: lib, label: tr('Analyser les morceaux non analysés', 'Analyze unanalyzed tracks'), run: () => {
      call<number>({ op: 'analyzeAll' }).then((n) => toast('info', n ? tr(`${n} morceaux en file d’analyse`, `${n} tracks queued`) : tr('Tout est déjà analysé', 'Everything is analyzed'))).catch(fail);
    } },
    { id: 'settings', group: app, label: tr('Réglages', 'Settings'), key: 'Ctrl+Comma', run: () => openSettings() },
    { id: 'shortcuts', group: app, label: tr('Raccourcis clavier', 'Keyboard shortcuts'), run: () => openSettings('keys') },
    { id: 'language', group: app, label: tr('Switch to English', 'Passer en français'), run: () => void patchSettings({ lang: tr('en', 'fr') }) },
    { id: 'backup', group: app, label: tr('Sauvegarder la bibliothèque', 'Back up library'), run: () => {
      call<string>({ op: 'backup' }).then((p) => toast('success', tr(`Sauvegarde créée : ${p}`, `Backup created: ${p}`))).catch(fail);
    } },
    { id: 'close', group: app, label: tr('Fermer', 'Close'), key: 'Escape', run: () => {
      closeMenu();
      closeModal();
      useOverlay.setState({ palette: false });
    } },
  ];
  memo = { key, list };
  return list;
}
