// État applicatif reçu du cœur, et sélection courante de la bibliothèque.
import { create } from 'zustand';
import { engineState, pushEngine, setEngineErrorHandler } from './engine';
import { setLang } from './i18n';
import { fail, toast } from './overlay';
import { loadPrefs, prefs } from './prefs';
import { share } from './share';
import { call, subscribe } from './transport';
import type { AppEvent, AppState, Catalog, EngineState, Job, Track } from './types';

interface Store {
  app: AppState | null;
  catalog: Catalog | null;
  online: boolean;
  /** Incrémenté à chaque changement de bibliothèque : les listes affichées se relisent. */
  library: number;
  selected: Track[];
  focusDeck: number;
}
export const useStore = create<Store>(() => ({
  app: null,
  catalog: null,
  online: true,
  library: 0,
  selected: [],
  focusDeck: 0,
}));

export function appState(): AppState {
  const a = useStore.getState().app;
  if (!a) throw new Error('application pas encore prête');
  return a;
}
export const useApp = <T,>(sel: (a: AppState) => T): T => useStore((s) => sel(s.app ?? appState()));
export const useSettings = <T,>(sel: (s: AppState['settings']) => T): T => useApp((a) => sel(a.settings));
export function catalog(): Catalog {
  const c = useStore.getState().catalog;
  if (!c) throw new Error('catalogue pas encore prêt');
  return c;
}

const listeners = new Map<AppEvent['type'], Set<(e: AppEvent) => void>>();
export function onEvent<T extends AppEvent['type']>(type: T, f: (e: Extract<AppEvent, { type: T }>) => void): () => void {
  const s = listeners.get(type) ?? new Set();
  listeners.set(type, s);
  s.add(f as (e: AppEvent) => void);
  return () => s.delete(f as (e: AppEvent) => void);
}

const waiting = new Map<number, { ok: (v: unknown) => void; no: (e: Error) => void }>();
const finished = new Map<number, Job>();
function settle(j: Job): void {
  if (j.state === 'running') return;
  const w = waiting.get(j.id);
  if (!w) {
    finished.set(j.id, j);
    if (finished.size > 50) finished.delete(finished.keys().next().value ?? 0);
    return;
  }
  waiting.delete(j.id);
  if (j.state === 'done') w.ok(j.result);
  else w.no(new Error(j.message ?? j.state));
}

/** Lance une tâche longue et attend son résultat, suivi de progression compris. */
export const job = async <T,>(op: { op: string; [k: string]: unknown }): Promise<T> => follow<T>(await call<number>(op));

/** Attend une tâche déjà lancée. */
export function follow<T>(id: number): Promise<T> {
  return new Promise<T>((ok, no) => {
    waiting.set(id, { ok: ok as (v: unknown) => void, no });
    const f = finished.get(id);
    if (f) settle(f);
  });
}

function handle(e: AppEvent): void {
  switch (e.type) {
    case 'engine':
      pushEngine(e.state);
      break;
    case 'app':
      useStore.setState((s) => ({ app: s.app ? share(s.app, e.state) : e.state }));
      if (document.documentElement.lang !== e.state.settings.lang) setLang(e.state.settings.lang);
      break;
    case 'toast':
      toast(e.level, e.text);
      break;
    case 'library':
      useStore.setState((s) => ({ library: s.library + 1 }));
      break;
    case 'job':
      settle(e.job);
      break;
    default:
      break;
  }
  listeners.get(e.type)?.forEach((f) => f(e));
}

async function refresh(): Promise<void> {
  const s = await call<{ app: AppState; engine: EngineState }>({ op: 'state' });
  pushEngine(s.engine);
  setLang(s.app.settings.lang);
  useStore.setState({ app: s.app });
}

/** Charge l'état initial, puis suit les événements jusqu'à la fermeture. */
export async function boot(): Promise<void> {
  setEngineErrorHandler(fail);
  await refresh();
  const cat = await call<Catalog>({ op: 'catalog' });
  loadPrefs(appState().settings.ui);
  // Premier lancement : la langue du système. Le choix fait à l'accueil ou dans les réglages l'emporte ensuite.
  const own = navigator.language.toLowerCase().startsWith('fr') ? 'fr' : 'en';
  if (!prefs().welcomed && appState().settings.lang !== own) {
    await call({ op: 'settings', patch: { lang: own } });
    await refresh();
  }
  useStore.setState({ catalog: cat });
  let first = true;
  subscribe(handle, (up) => {
    useStore.setState({ online: up });
    if (up && !first) void refresh().catch(fail);
    first = false;
  });
}

export const patchSettings = (patch: Record<string, unknown>) => call({ op: 'settings', patch }).catch(fail);

/** Deck le plus logique pour un chargement sans précision : vide, sinon à l'arrêt, sinon le moins audible. */
export function freeDeck(): number {
  const e = engineState();
  const c = appState().decks.slice(0, shown).map((d, i) => {
    const s = e.decks[i];
    const cross = s?.assign === 0 ? 1 - Math.max(0, e.crossfader) : s?.assign === 2 ? 1 + Math.min(0, e.crossfader) : 1;
    return { i, w: (d.track ? 1 : 0) + (s?.playing ? 10 + s.fader * cross : 0) };
  });
  return c.sort((a, b) => a.w - b.w || a.i - b.i)[0]?.i ?? 0;
}
let shown = 2;
/** Nombre de decks affichés : un chargement sans précision ne vise que ceux-là. */
export const setDecks = (n: number) => {
  shown = n;
};

export const load = (deck: number, id: number, play = false) => {
  useStore.setState({ focusDeck: deck });
  return call({ op: 'load', deck, id, play }).catch(fail);
};
export const run = (op: { op: string; [k: string]: unknown }) => call(op).catch(fail);

export async function preview(id: number, from = 0): Promise<void> {
  const on = appState().timeline.track === id;
  await run(on ? { op: 'previewStop' } : { op: 'previewTrack', id, from });
}
