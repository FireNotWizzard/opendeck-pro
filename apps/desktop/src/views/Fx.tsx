import { ChevronDown, Power, Save } from 'lucide-react';
import { useMemo, useState } from 'react';
import { busIndex, fx } from '../lib/engine';
import { beats as beatText, percent } from '../lib/format';
import { useAsync } from '../lib/hooks';
import { tr } from '../lib/i18n';
import { paramName } from '../lib/names';
import { confirm, fail, menuUnder, prompt, toast, type MenuItem } from '../lib/overlay';
import { usePrefs } from '../lib/prefs';
import { catalog, useApp } from '../lib/store';
import { useDeckStyle } from '../lib/theme';
import { call } from '../lib/transport';
import type { BusId, FxPreset, FxSetup } from '../lib/types';
import { Btn, Knob, cx } from '../ui/controls';
import { STEPS } from './Deck';

type Doc<T> = { name: string; data: T };
const NONE: FxSetup = { kind: 'none', params: [0, 0, 0], wet: 0, beats: 1 };

export function useUserFx() {
  const [presets, r1] = useAsync(() => call<Doc<FxSetup>[]>({ op: 'docList', kind: 'fxPreset' }), []);
  const [chains, r2] = useAsync(() => call<Doc<FxSetup[]>[]>({ op: 'docList', kind: 'fxChain' }), []);
  return { presets: presets ?? [], chains: chains ?? [], reload: () => {
    r1();
    r2();
  } };
}

/** Menu des préréglages : ceux de l'utilisateur d'abord, puis les catégories fournies. */
export function presetMenu(presets: Doc<FxSetup>[], pick: (s: FxSetup) => void, current: FxSetup, reload: () => void): MenuItem[] {
  const all = catalog().fx;
  const cats = [...new Set(all.map((p) => p.category))];
  return [
    { label: tr('Aucun', 'None'), checked: current.kind === 'none', run: () => pick(NONE) },
    ...(presets.length ? [{
      label: tr('Mes préréglages', 'My presets'),
      items: presets.map((p): MenuItem => ({
        label: p.name,
        items: [
          { label: tr('Charger', 'Load'), run: () => pick(p.data) },
          { label: tr('Supprimer', 'Delete'), danger: true, run: () => void call({ op: 'docDelete', kind: 'fxPreset', name: p.name }).then(reload).catch(fail) },
        ],
      })),
    }] : []),
    { sep: true, label: '' },
    ...cats.map((c): MenuItem => ({ label: paramName(c), items: all.filter((p) => p.category === c).map((p) => ({ label: p.name, checked: sameKind(p, current), run: () => pick(p.setup) })) })),
  ];
}
const sameKind = (p: FxPreset, s: FxSetup) => p.setup.kind === s.kind && p.setup.params.every((v, i) => Math.abs(v - (s.params[i] ?? 0)) < 0.005) && p.setup.beats === s.beats;

export function nameOf(s: FxSetup): string {
  if (s.kind === 'none') return tr('Vide', 'Empty');
  const all = catalog().fx;
  return (all.find((p) => sameKind(p, s)) ?? all.find((p) => p.setup.kind === s.kind))?.name ?? s.kind;
}

function Slot({ bus, slot, presets, reload }: { bus: BusId; slot: number; presets: Doc<FxSetup>[]; reload: () => void }) {
  const st = useApp((a) => a.mirror.fx[busIndex(bus)]?.[slot]);
  const setup = st?.setup ?? NONE;
  const on = st?.on ?? false;
  const names = catalog().fx.find((p) => p.setup.kind === setup.kind)?.params ?? ['', '', ''];
  const empty = setup.kind === 'none';
  const save = async () => {
    const name = await prompt(tr('Nom du préréglage', 'Preset name'), nameOf(setup));
    if (!name) return;
    call({ op: 'docSave', kind: 'fxPreset', name, data: setup }).then(() => {
      toast('success', tr('Préréglage enregistré', 'Preset saved'));
      reload();
    }).catch(fail);
  };
  const step = (d: number) => {
    const i = STEPS.reduce((b, x, k) => (Math.abs(x - setup.beats) < Math.abs((STEPS[b] ?? 1) - setup.beats) ? k : b), 0);
    fx({ t: 'beats', bus, slot, value: STEPS[Math.max(0, Math.min(STEPS.length - 1, i + d))] ?? 1 });
  };
  return (
    <div className={cx('fx-slot', on && !empty && 'live')}>
      <div className="fx-head">
        <Btn small on={on} disabled={empty} aria-label={tr(`Activer l’effet ${slot + 1}`, `Enable effect ${slot + 1}`)} onClick={() => fx({ t: 'enable', bus, slot, on: !on })}><Power size={12} /></Btn>
        <button type="button" className="fx-name" onClick={(e) => menuUnder(e.currentTarget, presetMenu(presets, (s) => {
          fx({ t: 'load', bus, slot, setup: s });
          if (s.kind !== 'none' && !on) fx({ t: 'enable', bus, slot, on: true });
        }, setup, reload))}>{nameOf(setup)} <ChevronDown size={12} /></button>
        <button type="button" className="icon tiny" disabled={empty} aria-label={tr('Enregistrer ce préréglage', 'Save this preset')} onClick={() => void save()}><Save size={12} /></button>
      </div>
      <div className={cx('fx-knobs', empty && 'off')}>
        <Knob size={34} label="Mix" value={setup.wet} reset={0.5} disabled={empty} format={percent} onChange={(value) => fx({ t: 'wet', bus, slot, value })} />
        {setup.params.map((v, i) => names[i] ? <Knob key={i} size={34} label={paramName(names[i])} value={v} reset={0.5} disabled={empty} format={percent} onChange={(value) => fx({ t: 'param', bus, slot, index: i, value })} /> : null)}
        {!empty && (
          <span className="fx-beats">
            <span className="stepper"><button type="button" aria-label={tr('Plus court', 'Shorter')} onClick={() => step(-1)}>−</button><b>{beatText(setup.beats)}</b><button type="button" aria-label={tr('Plus long', 'Longer')} onClick={() => step(1)}>+</button></span>
            <span className="knob-label">{tr('Temps', 'Beats')}</span>
          </span>
        )}
      </div>
    </div>
  );
}

function Rack({ bus, title, d, presets, chains, reload }: { bus: BusId; title: string; d?: number; presets: Doc<FxSetup>[]; chains: Doc<FxSetup[]>[]; reload: () => void }) {
  const style = useDeckStyle(d ?? 0);
  const chain = useApp((a) => a.mirror.fx[busIndex(bus)]);
  const saveChain = async () => {
    const name = await prompt(tr('Nom de la chaîne', 'Chain name'));
    if (name) call({ op: 'docSave', kind: 'fxChain', name, data: chain?.map((s) => s.setup) }).then(reload).catch(fail);
  };
  const load = (c: FxSetup[]) => c.forEach((setup, slot) => fx({ t: 'load', bus, slot, setup }));
  return (
    <section className="fx-rack" style={d === undefined ? undefined : style} aria-label={title}>
      <header>
        <b>{title}</b>
        <span className="grow" />
        <Btn small onClick={(e) => menuUnder(e.currentTarget, [
          { label: tr('Enregistrer cette chaîne…', 'Save this chain…'), run: () => void saveChain() },
          { label: tr('Vider', 'Clear'), run: () => load([NONE, NONE, NONE]) },
          ...(chains.length ? [{ sep: true, label: '' }] : []),
          ...chains.map((c): MenuItem => ({ label: c.name, items: [
            { label: tr('Charger', 'Load'), run: () => load(c.data) },
            { label: tr('Supprimer', 'Delete'), danger: true, run: () => void confirm(tr('Supprimer cette chaîne ?', 'Delete this chain?'), c.name, tr('Supprimer', 'Delete')).then((ok) => (ok ? call({ op: 'docDelete', kind: 'fxChain', name: c.name }).then(reload).catch(fail) : null)) },
          ] })),
        ])}>{tr('Chaîne', 'Chain')} <ChevronDown size={11} /></Btn>
      </header>
      {[0, 1, 2].map((s) => <Slot key={s} bus={bus} slot={s} presets={presets} reload={reload} />)}
    </section>
  );
}

/** Chaîne isolée, avec ses propres listes de préréglages. */
export function FxRack(p: { bus: BusId; title: string; d?: number }) {
  return <Rack {...p} {...useUserFx()} />;
}

export function FxDock() {
  const four = usePrefs((s) => s.layout === 'four');
  const [more, setMore] = useState(false);
  const user = useUserFx();
  const racks = useMemo(() => {
    const decks = (four ? [0, 1, 2, 3] : [0, 1]).map((i) => ({ bus: { kind: 'deck', index: i } as BusId, title: `Deck ${i + 1}`, d: i }));
    const rest = [{ bus: { kind: 'master' } as BusId, title: 'Master' }, { bus: { kind: 'sampler' } as BusId, title: 'Sampler' }, { bus: { kind: 'mic' } as BusId, title: tr('Micro', 'Mic') }];
    const stems = (four ? [0, 1, 2, 3] : [0, 1]).map((i) => ({ bus: { kind: 'stem', index: i } as BusId, title: `Stems ${i + 1}`, d: i }));
    return more ? [...rest.slice(1), ...stems] : [...decks, ...rest.slice(0, 1)];
  }, [four, more]);
  return (
    <div className="fx-dock">
      <div className="fx-racks">{racks.map((r) => <Rack key={r.title} {...r} {...user} />)}</div>
      <div className="dock-side">
        <Btn small on={!more} onClick={() => setMore(false)}>Decks</Btn>
        <Btn small on={more} onClick={() => setMore(true)}>{tr('Sampler, micro, stems', 'Sampler, mic, stems')}</Btn>
        <p className="hint">{tr(`${catalog().fx.length} préréglages fournis, et autant des vôtres que vous voulez.`, `${catalog().fx.length} presets included, plus as many of your own as you like.`)}</p>
      </div>
    </div>
  );
}
