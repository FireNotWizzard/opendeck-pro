import { Plus, Trash2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { num, tr } from '../lib/i18n';
import { closeModal, fail } from '../lib/overlay';
import { useDebounced, useAsync } from '../lib/hooks';
import { call } from '../lib/transport';
import type { Crate, Rule, SmartField, SmartOp } from '../lib/types';
import { Btn, Select } from '../ui/controls';
import { Modal } from '../ui/overlays';

type Kind = 'text' | 'num' | 'flag' | 'tag' | 'key';
const FIELDS = (): { v: SmartField; label: string; kind: Kind; unit?: string }[] => [
  { v: 'title', label: tr('Titre', 'Title'), kind: 'text' },
  { v: 'artist', label: tr('Artiste', 'Artist'), kind: 'text' },
  { v: 'album', label: 'Album', kind: 'text' },
  { v: 'genre', label: 'Genre', kind: 'text' },
  { v: 'tag', label: tr('Étiquette', 'Tag'), kind: 'tag' },
  { v: 'key', label: tr('Tonalité', 'Key'), kind: 'key' },
  { v: 'bpm', label: 'BPM', kind: 'num' },
  { v: 'energy', label: tr('Énergie', 'Energy'), kind: 'num', unit: '1-10' },
  { v: 'danceability', label: tr('Dansant', 'Danceability'), kind: 'num', unit: '0-100' },
  { v: 'vocal', label: tr('Présence de voix', 'Vocal presence'), kind: 'num', unit: '0-100' },
  { v: 'mood', label: tr('Humeur', 'Mood'), kind: 'num', unit: '0-100' },
  { v: 'year', label: tr('Année', 'Year'), kind: 'num' },
  { v: 'rating', label: tr('Note', 'Rating'), kind: 'num', unit: '0-5' },
  { v: 'playCount', label: tr('Nombre de lectures', 'Play count'), kind: 'num' },
  { v: 'addedDays', label: tr('Jours depuis l’ajout', 'Days since added'), kind: 'num' },
  { v: 'playedDays', label: tr('Jours depuis la dernière lecture', 'Days since last played'), kind: 'num' },
  { v: 'duration', label: tr('Durée (s)', 'Duration (s)'), kind: 'num' },
  { v: 'bitrate', label: tr('Débit (kb/s)', 'Bitrate (kb/s)'), kind: 'num' },
  { v: 'label', label: 'Label', kind: 'text' },
  { v: 'remixer', label: 'Remixer', kind: 'text' },
  { v: 'comment', label: tr('Commentaire', 'Comment'), kind: 'text' },
  { v: 'codec', label: 'Format', kind: 'text' },
  { v: 'path', label: tr('Emplacement', 'Path'), kind: 'text' },
  { v: 'source', label: tr('Provenance', 'Source'), kind: 'text' },
  { v: 'analyzed', label: tr('Analysé', 'Analyzed'), kind: 'flag' },
  { v: 'missing', label: tr('Fichier introuvable', 'File missing'), kind: 'flag' },
];
const OPS = (k: Kind): { v: SmartOp; label: string }[] => {
  const is = { v: 'is' as const, label: tr('est', 'is') };
  const isNot = { v: 'isNot' as const, label: tr('n’est pas', 'is not') };
  const empty = [{ v: 'isEmpty' as const, label: tr('est vide', 'is empty') }, { v: 'isNotEmpty' as const, label: tr('n’est pas vide', 'is not empty') }];
  if (k === 'flag') return [is];
  if (k === 'tag') return [is, isNot, { v: 'contains', label: tr('contient', 'contains') }, ...empty];
  if (k === 'key') return [{ v: 'compatible', label: tr('compatible avec', 'compatible with') }, is, isNot, ...empty];
  if (k === 'num') return [{ v: 'between', label: tr('entre', 'between') }, { v: 'gte', label: '≥' }, { v: 'lte', label: '≤' }, is, isNot, ...empty];
  return [{ v: 'contains', label: tr('contient', 'contains') }, { v: 'notContains', label: tr('ne contient pas', 'does not contain') }, is, isNot, { v: 'startsWith', label: tr('commence par', 'starts with') }, ...empty];
};
type Cond = Extract<Rule, { type: 'cond' }>;
type Group = Extract<Rule, { type: 'group' }>;
const fresh = (): Cond => ({ type: 'cond', field: 'bpm', op: 'between', value: 120, value2: 128 });

/** Prête à l'envoi : nombres convertis, valeurs inutiles retirées. */
export function clean(r: Rule): Rule {
  if (r.type === 'group') return { ...r, rules: r.rules.map(clean) };
  const f = FIELDS().find((x) => x.v === r.field);
  if (r.op === 'isEmpty' || r.op === 'isNotEmpty') return { type: 'cond', field: r.field, op: r.op };
  if (f?.kind === 'flag') return { type: 'cond', field: r.field, op: 'is', value: r.value !== false };
  const n = (v: unknown) => Number(String(v ?? '').replace(',', '.')) || 0;
  if (f?.kind === 'num') return r.op === 'between' ? { ...r, value: n(r.value), value2: n(r.value2) } : { type: 'cond', field: r.field, op: r.op, value: n(r.value) };
  const out: Cond = { type: 'cond', field: r.field, op: r.op, value: String(r.value ?? '') };
  return r.op === 'compatible' && r.value2 ? { ...out, value2: r.value2 } : out;
}

function CondRow({ r, set, remove }: { r: Cond; set: (r: Rule) => void; remove: () => void }) {
  const fields = FIELDS();
  const f = fields.find((x) => x.v === r.field) ?? { kind: 'text' as const, unit: undefined };
  const none = r.op === 'isEmpty' || r.op === 'isNotEmpty';
  const input = (k: 'value' | 'value2') => (
    <input className="field" aria-label={k === 'value' ? tr('Valeur', 'Value') : tr('Valeur maximale', 'Maximum')} inputMode={f.kind === 'num' ? 'decimal' : undefined} placeholder={f.unit} value={String(r[k] ?? '')} onChange={(e) => set({ ...r, [k]: e.target.value })} />
  );
  return (
    <div className="rule">
      <Select label={tr('Champ', 'Field')} value={r.field} options={fields} onChange={(v) => {
        const kind = fields.find((x) => x.v === v)?.kind ?? 'text';
        const same = kind === f.kind;
        set({ type: 'cond', field: v, op: same ? r.op : (OPS(kind)[0]?.v ?? 'is'), value: same ? r.value : kind === 'flag' ? true : kind === 'key' ? '8A' : '', value2: same ? r.value2 : null });
      }} />
      <Select label={tr('Condition', 'Condition')} value={r.op} options={OPS(f.kind)} onChange={(op) => set({ ...r, op })} />
      {none ? <span className="grow" /> : f.kind === 'flag' ? (
        <Select label={tr('Valeur', 'Value')} value={r.value === false ? 0 : 1} options={[{ v: 1, label: tr('oui', 'yes') }, { v: 0, label: tr('non', 'no') }]} onChange={(v) => set({ ...r, value: v === 1 })} />
      ) : f.kind === 'key' ? (
        <>
          <Select label={tr('Tonalité', 'Key')} value={String(r.value || '8A')} options={Array.from({ length: 24 }, (_, i) => `${(i >> 1) + 1}${i % 2 ? 'B' : 'A'}`).map((k) => ({ v: k, label: k }))} onChange={(v) => set({ ...r, value: v })} />
          {r.op === 'compatible' && <label className="check"><input type="checkbox" checked={r.value2 === 'boost'} onChange={(e) => set({ ...r, value2: e.target.checked ? 'boost' : null })} /> {tr('avec montée d’énergie (+7)', 'with energy boost (+7)')}</label>}
        </>
      ) : (
        <>
          {input('value')}
          {r.op === 'between' && <><span>{tr('et', 'and')}</span>{input('value2')}</>}
        </>
      )}
      <button type="button" className="icon" aria-label={tr('Retirer la règle', 'Remove rule')} onClick={remove}><Trash2 size={13} /></button>
    </div>
  );
}

function GroupBox({ g, set, remove, depth }: { g: Group; set: (r: Rule) => void; remove?: () => void; depth: number }) {
  const put = (i: number, r: Rule | null) => set({ ...g, rules: r ? g.rules.map((x, k) => (k === i ? r : x)) : g.rules.filter((_, k) => k !== i) });
  return (
    <div className="rule-group">
      <div className="rule-join">
        <Select label={tr('Combinaison', 'Match')} value={g.join} onChange={(join) => set({ ...g, join })} options={[
          { v: 'and', label: tr('Toutes ces règles', 'All of these') }, { v: 'or', label: tr('Au moins une de ces règles', 'Any of these') }, { v: 'not', label: tr('Aucune de ces règles', 'None of these') },
        ]} />
        <span className="grow" />
        <Btn small onClick={() => set({ ...g, rules: [...g.rules, fresh()] })}><Plus size={12} /> {tr('Règle', 'Rule')}</Btn>
        {depth < 3 && <Btn small onClick={() => set({ ...g, rules: [...g.rules, { type: 'group', join: 'or', rules: [fresh()] }] })}><Plus size={12} /> {tr('Groupe', 'Group')}</Btn>}
        {remove && <button type="button" className="icon" aria-label={tr('Retirer le groupe', 'Remove group')} onClick={remove}><Trash2 size={13} /></button>}
      </div>
      {g.rules.map((r, i) => (r.type === 'cond' ? <CondRow key={i} r={r} set={(x) => put(i, x)} remove={() => put(i, null)} /> : <GroupBox key={i} g={r} depth={depth + 1} set={(x) => put(i, x)} remove={() => put(i, null)} />))}
    </div>
  );
}

const IDEAS = (): { name: string; rule: Group }[] => [
  { name: tr('Montée en puissance', 'Peak time'), rule: { type: 'group', join: 'and', rules: [{ type: 'cond', field: 'energy', op: 'gte', value: 7 }, { type: 'cond', field: 'bpm', op: 'between', value: 122, value2: 134 }] } },
  { name: tr('Échauffement', 'Warm-up'), rule: { type: 'group', join: 'and', rules: [{ type: 'cond', field: 'energy', op: 'lte', value: 5 }, { type: 'cond', field: 'bpm', op: 'lte', value: 122 }] } },
  { name: tr('Oubliés mais bien notés', 'Forgotten favourites'), rule: { type: 'group', join: 'and', rules: [{ type: 'cond', field: 'rating', op: 'gte', value: 4 }, { type: 'cond', field: 'playedDays', op: 'gte', value: 90 }] } },
  { name: tr('Instrumentaux', 'Instrumentals'), rule: { type: 'group', join: 'and', rules: [{ type: 'cond', field: 'vocal', op: 'lte', value: 20 }] } },
];

export function SmartCrate({ crate, parent }: { crate: Crate | null; parent: number | null }) {
  const [name, setName] = useState(crate?.name ?? '');
  const [rule, setRule] = useState<Group>(() => (crate?.rules?.type === 'group' ? crate.rules : { type: 'group', join: 'and', rules: [crate?.rules ?? fresh()] }));
  const ready = useDebounced(JSON.stringify(clean(rule)), 200);
  const [count, setCount] = useState<number | null>(null);
  const [saved] = useAsync(() => call<{ name: string; data: Rule }[]>({ op: 'docList', kind: 'smartRule' }), []);
  useEffect(() => {
    let live = true;
    call<number>({ op: 'ruleCount', rule: JSON.parse(ready) as Rule }).then((n) => live && setCount(n)).catch(() => live && setCount(null));
    return () => {
      live = false;
    };
  }, [ready]);
  const save = async () => {
    const rules = clean(rule);
    try {
      if (crate) await call({ op: 'crateUpdate', id: crate.id, name, rules, color: null });
      else await call({ op: 'crateCreate', name, parent, rules });
      closeModal();
    } catch (e) {
      fail(e);
    }
  };
  const models = [...IDEAS().map((i) => ({ name: i.name, data: i.rule as Rule })), ...(saved ?? [])];
  return (
    <Modal title={crate ? tr('Playlist intelligente', 'Smart playlist') : tr('Nouvelle playlist intelligente', 'New smart playlist')} wide>
      <div className="line">
        <input className="field grow" autoFocus aria-label={tr('Nom', 'Name')} placeholder={tr('Nom de la playlist', 'Playlist name')} value={name} onChange={(e) => setName(e.target.value)} />
        <select className="select" aria-label={tr('Partir d’un modèle', 'Start from a template')} value="" onChange={(e) => {
          const m = models[Number(e.target.value)];
          if (!m) return;
          setRule(m.data.type === 'group' ? m.data : { type: 'group', join: 'and', rules: [m.data] });
          if (!name) setName(m.name);
        }}>
          <option value="">{tr('Partir d’un modèle', 'Start from a template')}</option>
          {models.map((m, i) => <option key={m.name} value={i}>{m.name}</option>)}
        </select>
      </div>
      <GroupBox g={rule} set={(r) => r.type === 'group' && setRule(r)} depth={0} />
      <footer className="modal-foot">
        <span data-testid="rule-count">{count === null ? tr('Règle incomplète', 'Incomplete rule') : tr(`${num(count)} morceaux correspondent`, `${num(count)} tracks match`)}</span>
        <span className="grow" />
        <Btn disabled={!name.trim()} title={tr('Réutiliser ces règles dans une autre playlist', 'Reuse these rules in another playlist')} onClick={() => void call({ op: 'docSave', kind: 'smartRule', name, data: clean(rule) }).catch(fail)}>{tr('Garder comme modèle', 'Keep as template')}</Btn>
        <Btn className="primary" disabled={!name.trim() || count === null} onClick={() => void save()}>{crate ? tr('Enregistrer', 'Save') : tr('Créer la playlist', 'Create playlist')}</Btn>
      </footer>
    </Modal>
  );
}
