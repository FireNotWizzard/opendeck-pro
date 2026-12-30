// Préférences d'affichage, enregistrées dans les réglages du cœur (`settings.ui`).
import { create } from 'zustand';
import { call } from './transport';
import type { SortKey } from './types';

export type Layout = 'pro' | 'two' | 'four' | 'prep' | 'timeline' | 'pads' | 'stems' | 'diag';
export type Side = 'automix' | 'sidelist' | 'related' | 'info' | 'lyrics';
export type Dock = 'library' | 'fx' | 'sampler' | 'pattern' | 'jam' | 'assistant' | 'mic';
export type PadMode = 'cue' | 'loops' | 'auto' | 'roll' | 'slicer' | 'jump' | 'pitch' | 'sampler' | 'stems' | 'padfx' | 'cueloop' | 'vinyl';

export const PALETTES = {
  signal: { fr: 'Signal', en: 'Signal', colors: ['#4da3ff', '#ffb224', '#35d0a5', '#c08bff'] },
  mono: { fr: 'Mono', en: 'Mono', colors: ['#e6e9ee', '#9aa3b0', '#c9ced6', '#7c8694'] },
  acid: { fr: 'Acide', en: 'Acid', colors: ['#c4f82a', '#ff5b3a', '#8c7bff', '#ffb224'] },
  club: { fr: 'Club', en: 'Club', colors: ['#20d5ff', '#ff3d9a', '#b8f23d', '#ff9d2e'] },
  heat: { fr: 'Braise', en: 'Ember', colors: ['#ffa424', '#ff4b4b', '#f7e04a', '#ff7ab8'] },
  frost: { fr: 'Givre', en: 'Frost', colors: ['#6ee7ff', '#8aa8ff', '#5cf2b8', '#d9b8ff'] },
} as const;

export interface Prefs {
  layout: Layout;
  dock: Dock;
  dockHeight: number;
  day: boolean;
  colors: [string, string, string, string];
  vertical: boolean;
  bands: boolean;
  /** Formes d'onde colorées par fréquence, ou de la couleur du deck. */
  waveColor: 'rgb' | 'deck';
  /** Mesures visibles dans le bandeau, de 2 à 32. */
  bars: number;
  eqWave: boolean;
  laptop: boolean;
  remain: boolean;
  /** Deux bandes et le filtre, comme sur une petite table : le médium reste neutre. */
  eqBands: 2 | 3;
  /** Horloge de la barre du haut : durée du set ou heure qu'il est. */
  topClock: 'set' | 'time';
  keyNotation: 'camelot' | 'musical';
  padMode: [PadMode, PadMode, PadMode, PadMode];
  /** Rangée de repères affichée sur chaque deck : 0 pour 1 à 8, 1 pour 9 à 16. */
  cueBank: [number, number, number, number];
  /** Pads sur une seule rangée de quatre. */
  fourPads: boolean;
  platter: boolean;
  /** Grande bibliothèque : les decks se réduisent à une ligne. */
  tall: boolean;
  dense: boolean;
  /** Écran Pro : colonne des listes et panneau de droite, ouverts ou non. */
  treeOpen: boolean;
  treeTab: 'lists' | 'history';
  sideOpen: boolean;
  /** Bande de mesures en bas de l'écran. */
  meters: boolean;
  side: Side;
  /** Morceaux mis de côté, gardés d'une soirée à l'autre. */
  sidelist: number[];
  /** Ligne de paroles en cours posée sur la forme d'onde. */
  lyricStrip: boolean;
  /** Paroles en grand dans la fenêtre des visuels. */
  karaoke: boolean;
  /** Le Sync accorde aussi la tonalité. */
  syncKey: boolean;
  jamFollow: boolean;
  jamRoot: number;
  jamScale: string;
  jamOctave: number;
  jamChords: boolean;
  columns: string[];
  sort: SortKey;
  desc: boolean;
  /** `[action, touche]` : un tableau, car la fusion des réglages n'efface jamais une clé d'objet. */
  keys: [string, string][];
  jumpBeats: number;
  loopBeats: number;
  crateWidth: number;
  welcomed: boolean;
  /** Contrôleurs inconnus déjà signalés : on ne propose qu'une fois de les configurer. */
  controllers: string[];
  /** Chercher une nouvelle version au démarrage : `ask` tant que l'utilisateur n'a pas répondu. */
  updates: 'ask' | 'on' | 'off';
  visual: 'tunnel' | 'spectrum' | 'liquid' | 'grid';
}

export const DEFAULTS: Prefs = {
  layout: 'pro',
  dock: 'library',
  dockHeight: 330,
  day: false,
  colors: [...PALETTES.signal.colors],
  vertical: false,
  bands: true,
  waveColor: 'rgb',
  bars: 8,
  eqWave: true,
  laptop: false,
  remain: true,
  eqBands: 3,
  topClock: 'set',
  keyNotation: 'camelot',
  padMode: ['cue', 'cue', 'cue', 'cue'],
  cueBank: [0, 0, 0, 0],
  fourPads: false,
  platter: true,
  tall: false,
  dense: false,
  treeOpen: true,
  treeTab: 'lists',
  sideOpen: true,
  meters: false,
  side: 'automix',
  sidelist: [],
  lyricStrip: false,
  karaoke: true,
  syncKey: false,
  jamFollow: true,
  jamRoot: 9,
  jamScale: 'minor',
  jamOctave: 4,
  jamChords: false,
  columns: ['no', 'state', 'wave', 'title', 'artist', 'duration', 'bpm', 'key', 'energy', 'genre', 'rating'],
  sort: 'artist',
  desc: false,
  keys: [],
  jumpBeats: 4,
  loopBeats: 4,
  crateWidth: 210,
  welcomed: false,
  controllers: [],
  updates: 'ask',
  visual: 'tunnel',
};

/** Ne garde que les clés connues et du bon type : un réglage abîmé ne doit pas empêcher l'ouverture. */
export function restore(raw: Record<string, unknown> | null | undefined): Prefs {
  const out = structuredClone(DEFAULTS) as unknown as Record<string, unknown>;
  for (const [k, d] of Object.entries(DEFAULTS) as [string, unknown][]) {
    const v = raw?.[k];
    const ok = Array.isArray(d) ? Array.isArray(v) && (['keys', 'columns', 'controllers', 'sidelist'].includes(k) || v.length === d.length) : typeof v === typeof d;
    if (ok) out[k] = v;
  }
  return out as unknown as Prefs;
}

interface Store extends Prefs {
  set: (p: Partial<Prefs>) => void;
}

let timer = 0;
let pending: Partial<Prefs> = {};
export function flushPrefs(): Promise<unknown> {
  clearTimeout(timer);
  const ui = pending;
  pending = {};
  return Object.keys(ui).length ? call({ op: 'settings', patch: { ui } }).catch(() => undefined) : Promise.resolve();
}

export const usePrefs = create<Store>((set) => ({
  ...DEFAULTS,
  set: (p) => {
    set(p);
    pending = { ...pending, ...p };
    clearTimeout(timer);
    timer = window.setTimeout(() => void flushPrefs(), 400);
  },
}));
export const prefs = () => usePrefs.getState();
export const setPrefs = (p: Partial<Prefs>) => usePrefs.getState().set(p);
export const loadPrefs = (raw: Record<string, unknown> | null) => usePrefs.setState(restore(raw));
