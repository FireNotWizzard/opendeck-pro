import { tr } from './i18n';
import { confirm, fail, prompt, type MenuItem } from './overlay';
import { prefs, setPrefs } from './prefs';
import { load, preview, run, useStore } from './store';
import { call } from './transport';
import type { Crate, Track } from './types';

const uniq = (v: string[]) => [...new Set(v)];

export async function removeTracks(ids: number[]): Promise<void> {
  const ok = await confirm(
    tr('Retirer de la bibliothèque ?', 'Remove from library?'),
    tr(`${ids.length} morceau(x) quitteront la bibliothèque, avec leurs repères. Les fichiers restent sur le disque.`, `${ids.length} track(s) will leave the library along with their cues. Files stay on disk.`),
    tr('Retirer', 'Remove'),
  );
  if (ok) await run({ op: 'tracksRemove', ids });
}

/** Crée une playlist déjà nommée et la remplit. */
export async function makeCrate(name: string, parent: number | null, tracks: number[]): Promise<void> {
  const id = await call<number>({ op: 'crateCreate', name, parent, rules: null });
  if (tracks.length) await call({ op: 'crateAdd', id, tracks });
}

export async function newCrate(parent: number | null, tracks: number[] = []): Promise<void> {
  const name = await prompt(tr('Nouvelle playlist', 'New playlist'), '', { placeholder: tr('Nom', 'Name'), ok: tr('Créer', 'Create') });
  if (name?.trim()) await makeCrate(name, parent, tracks).catch(fail);
}

export function trackMenu(tracks: Track[], crates: Crate[], inCrate: Crate | null, edit: (t: Track[]) => void): MenuItem[] {
  const t = tracks[0];
  if (!t) return [];
  const ids = tracks.map((x) => x.id);
  const decks = prefs().layout === 'four' ? [0, 1, 2, 3] : [0, 1];
  const manual = crates.filter((c) => !c.rules);
  const nested = (parent: number | null): MenuItem[] =>
    manual.filter((c) => c.parentId === parent).flatMap((c) => {
      const kids = nested(c.id);
      const add = { label: c.name, run: () => void run({ op: 'crateAdd', id: c.id, tracks: ids }) };
      return kids.length ? [add, { label: `${c.name} /`, items: kids }] : [add];
    });
  const tags = uniq(tracks.flatMap((x) => x.tags));
  return [
    ...decks.map((d): MenuItem => ({ label: tr(`Charger sur le deck ${d + 1}`, `Load to deck ${d + 1}`), run: () => void load(d, t.id) })),
    { label: tr('Pré-écouter', 'Preview'), hint: tr('Espace', 'Space'), run: () => void preview(t.id, t.duration * 0.3) },
    { sep: true, label: '' },
    { label: tr('Ajouter à la file Automix', 'Add to Automix queue'), run: () => void run({ op: 'automixAdd', ids, at: null }) },
    { label: tr('Jouer juste après en Automix', 'Play next in Automix'), run: () => void run({ op: 'automixAdd', ids, at: 0 }) },
    { label: tr('Ajouter à une playlist', 'Add to playlist'), items: [{ label: tr('Nouvelle playlist…', 'New playlist…'), run: () => void newCrate(null, ids) }, ...(manual.length ? [{ sep: true, label: '' }] : []), ...nested(null)] },
    ...(inCrate && !inCrate.rules ? [{ label: tr(`Retirer de « ${inCrate.name} »`, `Remove from “${inCrate.name}”`), run: () => void run({ op: 'crateRemove', id: inCrate.id, tracks: ids }) }] : []),
    { label: tr('Morceaux compatibles', 'Compatible tracks'), run: () => {
      useStore.setState({ selected: tracks });
      setPrefs({ dock: 'assistant' });
    } },
    { sep: true, label: '' },
    { label: tr('Modifier…', 'Edit…'), run: () => edit(tracks) },
    {
      label: tr('Note', 'Rating'),
      items: [5, 4, 3, 2, 1, 0].map((n) => ({ label: n ? '★'.repeat(n) : tr('Aucune', 'None'), checked: tracks.every((x) => x.rating === n), run: () => ids.forEach((id) => void run({ op: 'trackUpdate', id, patch: { rating: n } })) })),
    },
    {
      label: tr('Étiquettes', 'Tags'),
      items: [
        { label: tr('Ajouter une étiquette…', 'Add a tag…'), run: () => void prompt(tr('Étiquette', 'Tag')).then((v) => {
          const tag = v?.trim();
          if (tag) tracks.forEach((x) => void run({ op: 'trackUpdate', id: x.id, patch: { tags: uniq([...x.tags, tag]) } }));
        }) },
        ...tags.map((g): MenuItem => ({ label: g, checked: true, hint: tr('retirer', 'remove'), run: () => tracks.forEach((x) => void run({ op: 'trackUpdate', id: x.id, patch: { tags: x.tags.filter((y) => y !== g) } })) })),
      ],
    },
    { label: tr('Analyser', 'Analyze'), run: () => void run({ op: 'analyze', ids, unlock: tracks.some((x) => x.analyzed) }) },
    { label: tr('Préparer les stems', 'Prepare stems'), run: () => void run({ op: 'stemsPrepare', ids }) },
    {
      label: tr('Envoyer au sampler', 'Send to sampler'), disabled: t.duration > 600,
      items: Array.from({ length: 16 }, (_, i) => ({ label: `Pad ${i + 1}`, run: () => void run({ op: 'samplerLoad', bank: 0, slot: i, path: null, track: t.id }) })),
    },
    { sep: true, label: '' },
    { label: tr('Retirer de la bibliothèque…', 'Remove from library…'), danger: true, run: () => void removeTracks(ids) },
  ];
}
