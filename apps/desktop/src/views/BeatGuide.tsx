import { ChevronDown, ChevronLeft, ChevronRight, ChevronUp } from 'lucide-react';
import { useDeck, useEngine, deck } from '../lib/engine';
import { num, tr } from '../lib/i18n';
import { useApp, useSettings } from '../lib/store';

/**
 * Flèches de calage d'un deck : les mêmes que sur le contrôleur, calculées par le cœur. Le deck qui mène porte le
 * badge MASTER à leur place.
 */
export function BeatGuide({ d }: { d: number }) {
  const on = useSettings((s) => s.controllers.guide);
  const has = useApp((a) => !!a.decks[d]?.track);
  const leader = useDeck(d, (s) => s.leader);
  const tempo = useEngine((e) => e.guide[d]?.tempo ?? 0);
  const beat = useEngine((e) => e.guide[d]?.beat ?? 0);
  const diff = useEngine((e) => Math.round((e.guide[d]?.bpmDiff ?? 0) * 10) / 10);
  if (!has) return null;
  if (leader) return <span className="master-tag" title={tr('Ce deck donne le tempo aux autres', 'This deck sets the tempo for the others')}>MASTER</span>;
  const lead = <button type="button" className="master-tag off" title={tr('Faire de ce deck le maître du tempo', 'Make this deck the tempo master')} onClick={() => deck(d, { t: 'setLeader' })}>MASTER</button>;
  if (!on) return lead;
  const say = [
    tempo > 0 ? tr(`Ralentir de ${num(Math.abs(diff), 1)} BPM`, `Slow down by ${num(Math.abs(diff), 1)} BPM`) : tempo < 0 ? tr(`Accélérer de ${num(Math.abs(diff), 1)} BPM`, `Speed up by ${num(Math.abs(diff), 1)} BPM`) : '',
    beat > 0 ? tr('En retard : poussez le plateau', 'Late: push the platter') : beat < 0 ? tr('En avance : retenez le plateau', 'Early: hold the platter back') : '',
  ].filter(Boolean).join('. ') || tr('Calé sur le deck maître', 'Matched to the master deck');
  return (
    <span className="beat-guide" role="img" aria-label={say} title={say} data-testid={`guide-${d}`} data-ok={(!tempo && !beat) || undefined}>
      <ChevronLeft size={15} data-on={beat > 0 || undefined} />
      <span><ChevronUp size={13} data-on={tempo > 0 || undefined} /><ChevronDown size={13} data-on={tempo < 0 || undefined} /></span>
      <ChevronRight size={15} data-on={beat < 0 || undefined} />
      {lead}
    </span>
  );
}
