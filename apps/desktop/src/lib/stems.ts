// Stems : ceux que le modèle a produits, l'échange entre decks et l'installation d'un modèle.
import { engineState, send } from './engine';
import { useAsync } from './hooks';
import { num, tr } from './i18n';
import { STEMS } from './names';
import { fail, toast } from './overlay';
import { job, useApp, useSettings } from './store';
import { call } from './transport';
import type { DeckStems, EngineCmd, StemsInfo } from './types';

export const VOCALS = 0b00001;
export const DRUMS = 0b00010;
export const INSTRUMENTAL = 0b11110;
export const ALL = 0b11111;

/** Stems présents. Un modèle de voix range tout le reste dans « Autre », qui s'appelle alors « Instrumental ». */
export function present(parts: number): { i: number; name: string }[] {
  const two = parts === 0b10001;
  return STEMS().map((name, i) => ({ i, name: two && i === 4 ? 'Instrumental' : name })).filter(({ i }) => !parts || (parts >> i) & 1);
}

/** Coupe tout sauf `keep` (bit i = stem i). */
export const only = (deck: number, keep: number): EngineCmd[] => STEMS().map((_, stem) => ({ target: 'deck', deck, cmd: { t: 'stemMute', stem, on: ((keep >> stem) & 1) === 0 } }));

export type Holder = 'a' | 'both' | 'b' | 'none';
export function holder(mutesA: number, mutesB: number, stem: number): Holder {
  const [a, b] = [mutesA, mutesB].map((m) => ((m >> stem) & 1) === 0);
  return a && b ? 'both' : a ? 'a' : b ? 'b' : 'none';
}
/** Confie un stem à un deck, à l'autre ou aux deux, dans le même envoi pour que l'oreille n'entende qu'un seul geste. */
export const give = (a: number, b: number, stem: number, to: Holder): EngineCmd[] => [
  { target: 'deck', deck: a, cmd: { t: 'stemMute', stem, on: to !== 'a' && to !== 'both' } },
  { target: 'deck', deck: b, cmd: { t: 'stemMute', stem, on: to !== 'b' && to !== 'both' } },
];
/** Fait passer un stem de `a` à `b`, ou de `b` à `a` si `b` l'avait seul. */
export function stemSwap(a: number, b: number, stem: number): void {
  const [x, y] = [engineState().decks[a], engineState().decks[b]];
  if (!x?.stemsLoaded || !y?.stemsLoaded) return toast('info', tr('L’échange demande deux morceaux déjà séparés', 'Swapping needs two separated tracks'));
  send(...give(a, b, stem, holder(x.stemMutes, y.stemMutes, stem) === 'b' ? 'a' : 'b'));
}

export function toggleOnly(d: number, keep: number): void {
  const m = engineState().decks[d]?.stemMutes ?? 0;
  send(...only(d, (m & ALL) === (~keep & ALL) ? ALL : keep));
}
/** Écoute comparée : le fichier d'origine, puis la somme des stems, puis retour au mixage. */
export function nextListen(d: number): void {
  const now = engineState().decks[d]?.stemListen ?? 0;
  send({ target: 'deck', deck: d, cmd: { t: 'setStemListen', mode: now === 0 ? 'original' : now === 1 ? 'sum' : 'auto' } });
}

/** « SCNet-large · 4 stems · CPU INT8 » : toujours le moteur réel, et jamais « IA » pour un filtre. */
export function engineLabel(name: string, ai: boolean, stems: number, backend: string | null): string {
  if (!ai) return tr('Filtres, sans IA', 'Filters, no AI');
  return [name, `${stems} stems`, backend].filter(Boolean).join(' · ');
}
export const deckLabel = (s: DeckStems) => engineLabel(s.model, s.ai, present(s.parts).length, s.backend) + (s.cached ? tr(' · déjà calculé', ' · already computed') : '');

/** Ce qui sépare ici, relu quand un réglage change ou qu'un téléchargement se termine. */
export function useStemsInfo(): [StemsInfo | null, () => void, number | null] {
  const s = useSettings((x) => x.stems);
  const busy = useApp((a) => a.jobs).filter((j) => j.kind === 'model' && j.state === 'running');
  const [info, reload] = useAsync(() => call<StemsInfo>({ op: 'stemsInfo' }), [s, busy.length]);
  return [info, reload, busy[0]?.progress ?? null];
}

/** Télécharge un modèle, vérifie son empreinte et l'essaie. Le cœur le choisit lui-même s'il marche. */
export async function installModel(id: string, name: string): Promise<void> {
  try {
    const r = await job<{ speed: number | null; backend: string | null }>({ op: 'stemsInstall', model: id });
    const how = r.speed && r.backend ? ` : ${r.backend}, ${speedText(r.speed)}` : '';
    // Plus lent que la lecture : utilisable, mais seulement sur des morceaux préparés.
    if (r.speed && r.speed < 1) toast('warning', tr(`${name} est prêt${how}. Préparez vos morceaux à l’avance, ou choisissez un modèle plus léger.`, `${name} is ready${how}. Prepare your tracks ahead, or pick a lighter model.`));
    else toast('success', tr(`${name} est prêt${how}`, `${name} is ready${how}`));
  } catch (e) {
    fail(e);
  }
}
export function speedText(v: number): string {
  const n = num(v, v < 10 ? 1 : 0);
  return tr(`${n} fois la vitesse de lecture`, `${n} times playback speed`);
}
