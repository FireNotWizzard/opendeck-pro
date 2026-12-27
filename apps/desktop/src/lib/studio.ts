// Montage en cours : garde son contenu quand on change de vue, et s'enregistre tout seul.
import { create } from 'zustand';
import type { ParamId } from './timeline';
import { call } from './transport';
import { fail } from './overlay';
import { tr } from './i18n';
import type { Anchor, Cue, Project, Section, Track } from './types';

interface Studio {
  project: Project;
  past: Project[];
  future: Project[];
  sel: string[];
  cursor: number;
  pps: number;
  param: ParamId;
  tool: 'clips' | 'curves';
  snap: 0 | 1 | 4 | 16;
  saved: boolean;
}
const today = () => new Date().toISOString().slice(0, 10);
export const freshProject = (): Project => ({ name: `Mix ${today()}`, clips: [], masterDb: 0 });

export const useStudio = create<Studio>(() => ({
  project: freshProject(), past: [], future: [], sel: [], cursor: 0, pps: 6, param: 'volume', tool: 'clips', snap: 4, saved: true,
}));
export const studio = () => useStudio.getState();

let timer = 0;
export function saveProject(): Promise<unknown> {
  clearTimeout(timer);
  const p = studio().project;
  if (!p.clips.length) return Promise.resolve();
  return call({ op: 'docSave', kind: 'timeline', name: p.name, data: p }).then(() => useStudio.setState({ saved: studio().project === p })).catch(fail);
}
function later(): void {
  clearTimeout(timer);
  timer = window.setTimeout(() => void saveProject(), 1_200);
}

/** `merge` : pendant un geste, tout le mouvement ne compte que pour une annulation. */
export function edit(f: (p: Project) => Project, merge = false): void {
  const s = studio();
  const project = f(s.project);
  if (project === s.project) return;
  project.clips = [...project.clips].sort((a, b) => a.start - b.start);
  useStudio.setState({ project, past: merge ? s.past : [...s.past.slice(-99), s.project], future: [], saved: false, sel: s.sel.filter((id) => project.clips.some((c) => c.id === id)) });
  later();
}
export function undo(): void {
  const s = studio();
  const prev = s.past.at(-1);
  if (!prev) return;
  useStudio.setState({ project: prev, past: s.past.slice(0, -1), future: [s.project, ...s.future], saved: false });
  later();
}
export function redo(): void {
  const s = studio();
  const next = s.future[0];
  if (!next) return;
  useStudio.setState({ project: next, past: [...s.past, s.project], future: s.future.slice(1), saved: false });
  later();
}
export const openProject = (p: Project) => useStudio.setState({ project: p, past: [], future: [], sel: [], cursor: 0, saved: true });

export interface Details {
  track: Track;
  cues: Cue[];
  sections: Section[];
  anchors: Anchor[];
}
const details = new Map<number, Promise<Details | null>>();
/** Grille et sections d'un morceau ; oubliées si la bibliothèque change. */
export function detailsOf(id: number): Promise<Details | null> {
  const hit = details.get(id);
  if (hit) return hit;
  const p = call<Details>({ op: 'trackDetails', id }).catch(() => null);
  details.set(id, p);
  return p;
}
export const forgetDetails = () => details.clear();

export const paramLabel = (p: ParamId): string => ({
  volume: 'Volume', low: tr('Grave', 'Low'), mid: tr('Médium', 'Mid'), high: tr('Aigu', 'High'), filter: tr('Filtre', 'Filter'), fxWet: tr('Effet', 'Effect'),
  stem0: tr('Voix', 'Vocals'), stem1: tr('Batterie', 'Drums'), stem2: tr('Basse', 'Bass'), stem3: tr('Mélodie', 'Melody'), stem4: tr('Autre', 'Other'),
})[p];
