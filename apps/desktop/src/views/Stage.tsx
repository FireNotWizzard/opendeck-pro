import { useState } from 'react';
import { deck, useDeck } from '../lib/engine';
import { percent } from '../lib/format';
import { tr } from '../lib/i18n';
import { STEMS } from '../lib/names';
import { useApp } from '../lib/store';
import { useDeckStyle } from '../lib/theme';
import { Fader, Seg } from '../ui/controls';
import { DeckFoot, KeyChip, Pads, useDeckDrop } from './Deck';
import { SamplerDock } from './Sampler';
import { WaveStrip } from './Waves';
import { Crossfader } from './Mixer';

export { STEMS };

/** Vue Pads : deux grandes grilles et le sampler, pour jouer au doigt ou à l'écran tactile. */
export function PadsView() {
  const [pair, setPair] = useState(0);
  return (
    <main className="stage pads-view">
      <div className="waves">{[0, 1].map((d) => <WaveStrip key={d + pair} d={d + pair} />)}</div>
      <div className="stage-row">
        {[0, 1].map((d) => <BigPads key={d + pair} d={d + pair} />)}
      </div>
      <div className="stage-foot">
        <Seg<number> label="Decks" value={pair} options={[{ v: 0, label: 'Decks 1 / 2' }, { v: 2, label: 'Decks 3 / 4' }]} onChange={setPair} />
        <Crossfader />
      </div>
      <div className="panel"><SamplerDock big /></div>
    </main>
  );
}

function BigPads({ d }: { d: number }) {
  const style = useDeckStyle(d);
  const t = useApp((a) => a.decks[d]?.track);
  const fader = useDeck(d, (s) => s.fader);
  const semis = useDeck(d, (s) => Math.round(s.keyShift));
  const drop = useDeckDrop(d);
  return (
    <section ref={drop} className="panel big-pads" style={style} data-files={`deck:${d}`}>
      <header><b className="deck-no">{d + 1}</b><span className="grow"><strong>{t?.title ?? tr('Aucun morceau', 'No track')}</strong><small>{t?.artist}</small></span><KeyChip camelot={t?.camelot ?? null} semis={semis} /></header>
      <div className="big-row">
        <Pads d={d} big />
        <Fader value={fader} ticks={10} label={`Volume ${d + 1}`} format={percent} onChange={(value) => deck(d, { t: 'fader', value })} />
      </div>
      <DeckFoot d={d} />
    </section>
  );
}
