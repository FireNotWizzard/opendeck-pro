import { Check, ChevronLeft } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { bind, bindingOf, deduce, fits, owner, padRow, position, sameSource, ticker, type Learned } from '../lib/controllers';
import { essentials, settled, steps, type Step } from '../lib/guide';
import { num, tr } from '../lib/i18n';
import { confirm } from '../lib/overlay';
import { learn, listen } from '../lib/plug';
import { onEvent } from '../lib/store';
import type { Binding, HwDevice, Profile } from '../lib/types';
import { Btn, Seg, cx } from '../ui/controls';
import { labelOf } from './Mapping';

type Note = { good: boolean; text: string } | null;

/** Mesure à partir des octets reçus : un tour de plateau, ou le côté « + » du tempo. */
function Measure({ step, b, device, onDone, onSkip }: { step: Step; b: Binding; device: string; onDone: (kind: Binding['kind']) => void; onSkip: () => void }) {
  const [v, setV] = useState<number | null>(null);
  const turn = step.type === 'turn';
  useEffect(() => {
    const ticks = ticker(b);
    return onEvent('raw', (e) => {
      if (e.device !== device) return;
      if (turn) {
        const n = ticks(e.bytes);
        if (n) setV((x) => (x ?? 0) + n);
      } else {
        const p = position(b.source, e.bytes);
        if (p !== null) setV(p);
      }
    });
  }, [b, device, turn]);
  const ready = v !== null && (turn ? Math.abs(v) >= 8 : Math.abs(v - 0.5) > 0.3);
  return (
    <>
      <div className="guide-live">
        {turn ? <b>{num(Math.abs(v ?? 0))} {tr('crans', 'ticks')}</b> : <div className="guide-bar"><i style={{ width: `${(v ?? 0) * 100}%` }} /></div>}
      </div>
      <div className="actions">
        {turn && v !== null && <Btn onClick={() => setV(null)}>{tr('Recommencer le tour', 'Start the turn again')}</Btn>}
        <Btn onClick={onSkip}>{tr('Passer', 'Skip')}</Btn>
        <Btn className="primary" disabled={!ready} onClick={() => onDone(turn ? { ...b.kind, step: 1 / (v ?? 1) } : { ...b.kind, invert: (v ?? 1) < 0.5 })}><Check size={14} /> {tr('Valider', 'Confirm')}</Btn>
      </div>
    </>
  );
}

/** Assistant : on bouge chaque commande quand il la demande. Tout est enregistré au fur et à mesure. */
export function Guide({ device, profile: p, onSave, onClose }: { device: HwDevice; profile: Profile; onSave: (p: Profile) => void; onClose: (all: boolean) => void }) {
  const [decks, setDecks] = useState(() => Math.max(2, ...p.bindings.map((b) => (b.deck ?? 0) + 1)) > 2 ? 4 : 2);
  const plan = useMemo(() => steps(decks), [decks]);
  // Les réglages d'un profil repris ne sont pas remesurés, sauf si on y revient soi-même.
  const [done, setDone] = useState<ReadonlySet<string>>(() => new Set(plan.filter((s) => (s.type === 'turn' || s.type === 'plus') && bindingOf(p, s.a)).map((s) => s.id)));
  const after = (from: number, q: Profile, d: ReadonlySet<string>) => {
    const i = plan.findIndex((s, k) => k > from && !settled(s, q, d));
    return i < 0 ? plan.length : i;
  };
  const [at, setAt] = useState(() => after(-1, p, done));
  const [trail, setTrail] = useState<number[]>([]);
  const [note, setNote] = useState<Note>(null);
  const [clash, setClash] = useState<{ l: Learned; b: Binding } | null>(null);
  const [round, setRound] = useState(0);
  const [found, setFound] = useState(false);
  const last = useRef<Learned['source'] | null>(null);
  const step = plan[at];
  const learning = !!step && !found && (step.type === 'learn' || step.type === 'pads');

  /** Retour sur une question : la même commande peut y répondre de nouveau. */
  const forget = () => {
    last.current = null;
    setNote(null);
  };
  const go = (i: number, back = false) => {
    setTrail((t) => (back ? t.slice(0, -1) : [...t, at]));
    setAt(i);
    setFound(false);
    setClash(null);
    if (back) forget();
  };
  /** Passe à la suite avec le profil et les étapes closes à jour. */
  const next = (q: Profile, d: ReadonlySet<string>) => {
    setDone(d);
    go(after(at, q, d));
  };
  const nextRef = useRef<() => void>(() => undefined);

  // Tant que l'assistant est ouvert, le contrôleur ne pilote rien ; renouvelé à chaque étape, car le silence expire seul.
  const quiet = at < plan.length;
  useEffect(() => listen(quiet), [at, quiet]);
  useEffect(() => () => listen(false), []);

  const take = useCallback((l: Learned, force: boolean) => {
    if (!step) return;
    const again = () => setRound((r) => r + 1);
    const name = labelOf(step.a);
    // Fin du geste précédent.
    if (last.current && sameSource(last.current, l.source)) return again();
    if (!fits(step.need, l.kind.type) || (step.need === 'any' && l.kind.type === 'button')) {
      setNote({ good: false, text: step.need === 'button' ? tr('Il faut un bouton pour cette fonction.', 'This function needs a button.') : tr('Il faut une commande qui se tourne ou se glisse.', 'This function needs a control you turn or slide.') });
      return again();
    }
    let q = p;
    const d = new Set(done);
    const deck = step.a.deck ?? 0;
    if (step.type === 'pads') {
      const first = bindingOf(p, { ...step.a, index: 0 });
      const row = first && padRow(first.source, l.source);
      if (!row) {
        setNote({ good: false, text: tr('Ces pads ne se suivent pas : on les fait un par un.', 'These pads are not in a row: let’s do them one by one.') });
        d.add(step.id);
        last.current = l.source;
        return next(p, d);
      }
      row.forEach((source, index) => {
        if (index) q = bind(q, { ...step.a, index }, { source, kind: l.kind });
      });
      plan.filter((s) => s.a.action === 'hotcue' && s.a.deck === deck).forEach((s) => d.add(s.id));
    } else {
      // Même signal que le bord du plateau : le capteur de contact suffit à faire la différence.
      const jog = step.a.action === 'scratch' ? bindingOf(p, { action: 'jog', deck }) : undefined;
      const b = owner(p, l.source, step.a);
      if (jog && sameSource(jog.source, l.source)) d.add(step.id);
      else if (b && !force) {
        setClash({ l, b });
        return again();
      } else q = bind(p, step.a, l);
    }
    const more = deck > 0 ? deduce(q, 0, deck) : { profile: q, added: 0 };
    if (more.profile !== p) onSave(more.profile);
    last.current = l.source;
    setNote({ good: true, text: more.added > 0 ? tr(`${name} : c’est noté. ${more.added} autres commandes du deck ${deck + 1} ont été déduites du deck 1.`, `${name}: got it. ${more.added} more controls of deck ${deck + 1} were worked out from deck 1.`) : tr(`${name} : c’est noté.`, `${name}: got it.`) });
    setClash(null);
    setFound(true);
    nextRef.current = () => next(more.profile, d);
    // `next` ne dépend que de l'étape, du plan et du profil, déjà suivis.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step, p, done, plan, at]);

  useEffect(() => {
    if (!learning || !step) return;
    learn(step.need);
    const off = onEvent('learned', (e) => {
      if (e.device === device.name) return take(e, false);
      setNote({ good: false, text: tr(`Ce geste vient d’un autre appareil : ${e.device}.`, `That came from another device: ${e.device}.`) });
      setRound((r) => r + 1);
    });
    return () => {
      off();
      learn(null);
    };
  }, [learning, step, round, take, device.name]);

  // Avant la question suivante, on attend que la main s'arrête ; un appareil qui parle sans cesse n'est attendu qu'un instant.
  useEffect(() => {
    if (!found) return;
    const fire = () => nextRef.current();
    const max = window.setTimeout(fire, 1_600);
    let calm = window.setTimeout(fire, 550);
    const off = onEvent('raw', () => {
      clearTimeout(calm);
      calm = window.setTimeout(fire, 550);
    });
    return () => {
      clearTimeout(max);
      clearTimeout(calm);
      off();
    };
  }, [found]);

  const skip = () => {
    if (!step) return;
    const d = new Set(done).add(step.id);
    // Sans première réponse, les questions qui en dépendent n'ont pas lieu d'être.
    if (step.type === 'pads') plan.filter((s) => s.a.action === 'hotcue' && s.a.deck === step.a.deck && !s.a.index).forEach((s) => d.add(s.id));
    setNote(null);
    next(p, d);
  };
  const measured = (kind: Binding['kind']) => {
    if (!step) return;
    const wheel = (b: Binding) => b.deck === step.a.deck && (step.type === 'turn' ? b.action === 'jog' || b.action === 'scratch' : b.action === 'tempo');
    const q = { ...p, bindings: p.bindings.map((b) => (wheel(b) ? { ...b, kind: step.type === 'turn' ? { ...b.kind, step: kind.step } : kind } : b)) };
    onSave(q);
    setNote({ good: true, text: step.type === 'turn' ? tr('Plateau mesuré', 'Platter measured') : tr('Sens du tempo retenu', 'Tempo direction saved') });
    next(q, new Set(done).add(step.id));
  };
  const parts = [...new Set(plan.map((s) => s.part))];
  const jump = (part: string) => {
    const own = plan.map((s, i) => ({ s, i })).filter((x) => x.s.part === part);
    const i = own.find((x) => !settled(x.s, p, done))?.i ?? own[0]?.i;
    if (i !== undefined) go(i);
    forget();
  };

  if (!step) {
    const missing = essentials(decks).filter((a) => !bindingOf(p, a));
    return (
      <div className="guide-box" data-testid="guide">
        <h2>{tr('C’est prêt', 'All set')}</h2>
        <p className="lead">{tr(`${num(p.bindings.length)} commandes sont associées et votre contrôleur pilote déjà les decks. Chargez un morceau et essayez.`, `${num(p.bindings.length)} controls are mapped and your controller already drives the decks. Load a track and try it.`)}</p>
        {missing.length > 0 && <p className="lead">{tr('Pas encore associées :', 'Not mapped yet:')} {missing.map(labelOf).join(', ')}.</p>}
        <div className="actions">
          <Btn onClick={() => onClose(true)}>{tr('Voir toutes les commandes', 'See all controls')}</Btn>
          <Btn className="primary" onClick={() => onClose(false)}>{tr('Terminer', 'Finish')}</Btn>
        </div>
      </div>
    );
  }
  const measure = step.type === 'turn' || step.type === 'plus' ? bindingOf(p, step.a) : undefined;
  return (
    <div className="guide-box" data-testid="guide">
      <div className="line">
        <div className="guide-parts" role="group" aria-label={tr('Étapes', 'Steps')}>
          {parts.map((x) => {
            const left = plan.filter((s) => s.part === x && !settled(s, p, done)).length;
            const made = plan.filter((s) => s.part === x && s.type === 'learn' && (done.has(s.id) || bindingOf(p, s.a))).length;
            return <button type="button" key={x} aria-current={x === step.part ? 'step' : undefined} onClick={() => jump(x)}>{x}<i style={{ width: `${(made / Math.max(1, made + left)) * 100}%` }} /></button>;
          })}
        </div>
        <span className="grow" />
        <Seg<number> label={tr('Nombre de decks', 'Number of decks')} value={decks} options={[{ v: 2, label: '2 decks' }, { v: 4, label: '4 decks' }]} onChange={(n) => {
          // Même position dans la nouvelle liste : les decks ajoutés viennent après.
          const i = steps(n).findIndex((s) => s.id === step.id);
          setTrail([]);
          setDecks(n);
          setAt(Math.max(0, i));
        }} />
      </div>
      <h2 data-step={step.id}>{step.ask}</h2>
      {step.hint && <p className="hint">{step.hint}</p>}
      {measure ? <Measure key={step.id} step={step} b={measure} device={device.name} onDone={measured} onSkip={skip} /> : (
        <>
          <div className={cx('guide-live', found && 'ok')}>{found ? <><Check size={18} /> {tr('Reconnu', 'Got it')}</> : <><span className="spin" /> {tr('En attente de votre geste', 'Waiting for you')}</>}</div>
          {clash && !found && (
            <div className="guide-note">
              <span className="grow">{tr(`Cette commande sert déjà à « ${labelOf(clash.b)} ». Bougez-en une autre, ou remplacez.`, `This control is already used for “${labelOf(clash.b)}”. Move another one, or replace it.`)}</span>
              <Btn small onClick={() => take(clash.l, true)}>{tr('Remplacer', 'Replace')}</Btn>
            </div>
          )}
          <div className="actions">
            <Btn disabled={!trail.length} onClick={() => go(trail.at(-1) ?? 0, true)}><ChevronLeft size={14} /> {tr('Précédent', 'Back')}</Btn>
            <Btn onClick={skip}>{tr('Je n’ai pas cette commande', 'I don’t have this control')}</Btn>
          </div>
        </>
      )}
      <p className={cx('guide-last', note && !note.good && 'bad')} role="status">{note?.text ?? ' '}</p>
      <div className="line">
        <small className="grow">{tr('Tout est enregistré au fur et à mesure.', 'Everything is saved as you go.')}</small>
        <Btn small onClick={() => {
          if (essentials(decks).every((a) => bindingOf(p, a))) return onClose(false);
          void confirm(tr('Arrêter l’assistant ?', 'Stop the assistant?'), tr('Les commandes déjà faites sont gardées. Vous pourrez reprendre où vous en étiez.', 'What you already did is kept. You can pick up where you left off.'), tr('Arrêter', 'Stop'), false).then((ok) => ok && onClose(false));
        }}>{tr('Arrêter là', 'Stop here')}</Btn>
      </div>
    </div>
  );
}
