import { Check, ChevronLeft, ChevronRight, Lightbulb, X } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { create } from 'zustand';
import { bind, fits, sameSource, sourceName, strip, watcher, type Act, type Need } from '../lib/controllers';
import { tr } from '../lib/i18n';
import { closeModal, fail, toast } from '../lib/overlay';
import { learn, listen, onBytes, storeProfile } from '../lib/plug';
import { setPrefs } from '../lib/prefs';
import { onEvent, run, useApp } from '../lib/store';
import { call } from '../lib/transport';
import type { Binding, ControlSource, Profile } from '../lib/types';
import { Btn, cx } from '../ui/controls';
import { catalogue, labelOf } from './Mapping';

export const useBench = create<{ device: string | null }>(() => ({ device: null }));
/** Banc de test d'un contrôleur : chaque bouton, chaque voyant, et la correction de ceux qui diffèrent. */
export function openBench(device: string): void {
  closeModal();
  setPrefs({ layout: 'diag' });
  useBench.setState({ device });
}

const key = (s: ControlSource, a: Act) => JSON.stringify([s, strip(a)]);
/** Fonctions qui n'existent que comme voyants. */
const lampName = (a: Act & { up?: boolean; left?: boolean }): string => {
  const at = a.deck === undefined ? '' : `Deck ${a.deck + 1} · `;
  switch (a.action) {
    case 'tempoArrow': return at + (a.up ? tr('Flèche ralentir', 'Slow down arrow') : tr('Flèche accélérer', 'Speed up arrow'));
    case 'beatArrow': return at + (a.left ? tr('Flèche pousser le plateau', 'Push platter arrow') : tr('Flèche retenir le plateau', 'Hold platter arrow'));
    case 'tempoZero': return at + tr('Tempo au neutre', 'Tempo at zero');
    case 'power': return tr('Contrôleur prêt', 'Controller ready');
    default: return labelOf(strip(a));
  }
};

export function Bench({ name }: { name: string }) {
  const device = useApp((a) => a.hardware.devices.find((d) => d.name === name && d.connected));
  const from = device?.profile ?? null;
  const [p, setP] = useState<Profile | null>(null);
  const [seen, setSeen] = useState<ReadonlySet<string>>(new Set());
  const [fixing, setFixing] = useState<Binding | null>(null);
  const [lit, setLit] = useState<number | null>(null);
  const [sweep, setSweep] = useState(false);
  const [hunt, setHunt] = useState<{ led: number; n: number; auto: boolean } | null>(null);

  useEffect(() => {
    if (from) call<Profile | null>({ op: 'hwProfile', name: from }).then(setP).catch(fail);
  }, [from]);

  // Les gestes ne touchent pas aux decks pendant le test. Renouvelé : la protection expire d'elle-même.
  useEffect(() => {
    listen(true);
    const t = window.setInterval(() => listen(true), 25_000);
    return () => {
      clearInterval(t);
      listen(false);
      void run({ op: 'hwLamp', device: name, source: null });
    };
  }, [name]);

  const watch = useMemo(() => (p?.bindings ?? []).map((b) => ({ id: key(b.source, b), hit: watcher(b.source) })), [p]);
  useEffect(() => onBytes((l) => {
    if (l.device !== name) return;
    const hits = watch.filter((w) => w.hit(l.bytes)).map((w) => w.id);
    if (hits.length) setSeen((s) => (hits.every((h) => s.has(h)) ? s : new Set([...s, ...hits])));
  }), [name, watch]);

  const save = useCallback((n: Profile) => {
    setP(n);
    void storeProfile(n);
  }, []);

  useEffect(() => {
    if (!fixing || !p) return;
    const need: Need = fixing.kind.type === 'button' ? 'button' : fixing.kind.type === 'relative' ? 'relative' : 'absolute';
    learn(need);
    const off = onEvent('learned', (e) => {
      if (!fits(need, e.kind.type)) {
        learn(need);
        return;
      }
      // Même fonction, même sens, même voyant : seul le numéro change.
      const led = p.leds.find((x) => sameSource(x.target, fixing.source));
      const next = bind({ ...p, bindings: p.bindings.filter((b) => b !== fixing) }, strip(fixing), { source: e.source, kind: fixing.kind });
      save({ ...next, leds: led ? p.leds : next.leds });
      toast('success', `${labelOf(fixing)} : ${sourceName(e.source)}`);
      setFixing(null);
    });
    return () => {
      off();
      learn(null);
    };
  }, [fixing, p, save]);

  const lamp = useCallback((source: ControlSource | null, value = 127) => run({ op: 'hwLamp', device: name, source, value }), [name]);
  const last = useRef<{ s: ControlSource; off: number } | null>(null);
  const light = useCallback((s: ControlSource | null, on = 127, off = 0) => {
    if (last.current) void lamp(last.current.s, last.current.off);
    last.current = s && { s, off };
    if (s) void lamp(s, on);
  }, [lamp]);

  // Tous les voyants l'un après l'autre.
  useEffect(() => {
    const l = sweep && lit !== null ? p?.leds[lit] : undefined;
    if (!sweep || !p) return;
    if (!l) {
      const t = window.setTimeout(() => {
        light(null);
        setSweep(false);
        setLit(null);
      }, 0);
      return () => clearTimeout(t);
    }
    light(l.target, l.on, l.off);
    const t = window.setTimeout(() => setLit((i) => (i ?? 0) + 1), 450);
    return () => clearTimeout(t);
  }, [sweep, lit, p, light]);

  // Recherche d'un voyant : chaque numéro du même canal s'allume un court instant.
  const target = hunt && p?.leds[hunt.led]?.target;
  const probe = useMemo(() => (hunt && target && 'number' in target ? { ...target, number: hunt.n } : null), [hunt, target]);
  useEffect(() => {
    if (!probe || !hunt) return;
    light(probe, p?.leds[hunt.led]?.on, 0);
    if (!hunt.auto) return;
    const t = window.setTimeout(() => setHunt((h) => h && { ...h, n: (h.n + 1) % 128 }), 280);
    return () => clearTimeout(t);
  }, [probe, hunt, p, light]);
  const stop = () => {
    light(null);
    setHunt(null);
    setSweep(false);
    setLit(null);
  };

  const order = useMemo(() => new Map(catalogue().flatMap((g) => g.items).map((e, i) => [JSON.stringify(e.a), i])), []);
  const rows = useMemo(() => {
    const at = (b: Binding) => order.get(JSON.stringify(strip(b))) ?? order.size;
    return [...(p?.bindings ?? [])].sort((a, b) => at(a) - at(b));
  }, [p, order]);
  const close = () => {
    light(null);
    useBench.setState({ device: null });
  };
  const ok = rows.filter((b) => seen.has(key(b.source, b))).length;
  return (
    <section className="panel wiz bench" data-testid="bench">
      <header><b>{tr(`Test de ${name}`, `Testing ${name}`)}</b><span className="grow" /><button type="button" className="icon" aria-label={tr('Fermer', 'Close')} onClick={close}><X size={16} /></button></header>
      {!p ? <p className="hint">{device ? tr('Lecture du réglage', 'Reading the mapping') : tr('Contrôleur débranché.', 'Controller unplugged.')}</p> : (
        <>
          <p className="lead">{tr('Actionnez chaque commande : elle se coche ici, sans toucher à la musique. Si une autre ligne se coche, corrigez-la d’un clic. Le réglage corrigé reste sur cet ordinateur.', 'Use each control: it gets ticked here without affecting the music. If another line lights up, fix it in one click. The fixed mapping stays on this computer.')}</p>
          <div className="progress"><i style={{ width: `${(ok / Math.max(1, rows.length)) * 100}%` }} /><span>{ok} / {rows.length}</span></div>
          {fixing && <div className="learn on"><b>{tr(`« ${labelOf(fixing)} » : actionnez la bonne commande`, `“${labelOf(fixing)}”: use the right control`)}</b><Btn small onClick={() => setFixing(null)}>{tr('Annuler', 'Cancel')}</Btn></div>}
          <div className="bench-list">
            {rows.map((b) => {
              const done = seen.has(key(b.source, b));
              return (
                <div key={key(b.source, b)} className={cx('bench-row', done && 'ok')}>
                  {done ? <Check size={14} /> : <i />}
                  <span className="grow">{labelOf(b)}<small>{sourceName(b.source)}</small></span>
                  <Btn small onClick={() => setFixing(b)}>{tr('Corriger', 'Fix')}</Btn>
                </div>
              );
            })}
          </div>
          <h3>{tr('Voyants', 'LEDs')}</h3>
          <div className="line wrap">
            <Btn on={sweep} onClick={() => {
              if (sweep) return stop();
              setHunt(null);
              setLit(0);
              setSweep(true);
            }}>{sweep ? tr('Arrêter', 'Stop') : tr('Allumer tous les voyants un par un', 'Light every LED one by one')}</Btn>
            {sweep && lit !== null && p.leds[lit] && <b>{lampName(p.leds[lit])}</b>}
          </div>
          {hunt && probe && (
            <div className="learn on">
              <b>{tr(`« ${lampName(p.leds[hunt.led] as Act)} » : numéro ${hunt.n} allumé`, `“${lampName(p.leds[hunt.led] as Act)}”: number ${hunt.n} lit`)}</b>
              <button type="button" className="icon" aria-label={tr('Numéro précédent', 'Previous number')} onClick={() => setHunt({ ...hunt, auto: false, n: (hunt.n + 127) % 128 })}><ChevronLeft size={15} /></button>
              <button type="button" className="icon" aria-label={tr('Numéro suivant', 'Next number')} onClick={() => setHunt({ ...hunt, auto: false, n: (hunt.n + 1) % 128 })}><ChevronRight size={15} /></button>
              <Btn small className="primary" onClick={() => {
                save({ ...p, leds: p.leds.map((l, i) => (i === hunt.led ? { ...l, target: probe } : l)) });
                stop();
              }}>{tr('C’est celui-ci', 'This is the one')}</Btn>
              <Btn small onClick={stop}>{tr('Annuler', 'Cancel')}</Btn>
            </div>
          )}
          <div className="bench-list">
            {p.leds.map((l, i) => (
              <div key={`${JSON.stringify(l.target)}${i}`} className={cx('bench-row', lit === i && 'ok')}>
                <button type="button" className={cx('icon', lit === i && 'on')} aria-pressed={lit === i} aria-label={tr(`Allumer ${lampName(l)}`, `Light ${lampName(l)}`)} onClick={() => {
                  setSweep(false);
                  setHunt(null);
                  light(lit === i ? null : l.target, l.on, l.off);
                  setLit(lit === i ? null : i);
                }}><Lightbulb size={14} /></button>
                <span className="grow">{lampName(l)}<small>{sourceName(l.target)}</small></span>
                {'number' in l.target && <Btn small onClick={() => {
                  setSweep(false);
                  setLit(null);
                  setHunt({ led: i, n: 0, auto: true });
                }}>{tr('Chercher', 'Find')}</Btn>}
              </div>
            ))}
          </div>
        </>
      )}
    </section>
  );
}
