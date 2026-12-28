import { useState } from 'react';
import { deck, useDeck } from '../lib/engine';
import { db, eqGain, eqKnob, linToDb, percent } from '../lib/format';
import { tr } from '../lib/i18n';
import { STEMS } from '../lib/names';
import { run, useApp } from '../lib/store';
import { STEM_COLORS, useDeckStyle } from '../lib/theme';
import type { BusId, StemFx } from '../lib/types';
import { openSettings } from '../lib/actions';
import { Btn, Empty, Fader, Knob, Seg, Select, cx } from '../ui/controls';
import { DeckFoot, KeyChip, Pads, useDeckDrop } from './Deck';
import { SamplerDock } from './Sampler';
import { WaveStrip } from './Waves';
import { FxRack } from './Fx';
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

const STEM_FX = (): { v: StemFx; label: string }[] => [
  { v: 'off', label: tr('Effet rapide : aucun', 'Quick effect: none') }, { v: 'vocalEcho', label: tr('Écho de voix', 'Vocal echo') }, { v: 'instrumentalEcho', label: tr('Écho instrumental', 'Instrumental echo') },
  { v: 'instrumentalBraker', label: tr('Frein instrumental', 'Instrumental brake') }, { v: 'drumsEcho', label: tr('Écho de batterie', 'Drum echo') },
];

function StemDeck({ d }: { d: number }) {
  const style = useDeckStyle(d);
  const info = useApp((a) => a.decks[d]);
  const loaded = useDeck(d, (s) => s.stemsLoaded);
  const gains = useDeck(d, (s) => s.stemGains);
  const mutes = useDeck(d, (s) => s.stemMutes);
  const solos = useDeck(d, (s) => s.stemSolos);
  const fxMode = useDeck(d, (s) => s.stemFx);
  const mask = useApp((a) => a.mirror.stemFxMask[d] ?? 0);
  // L'égaliseur par stem n'est pas publié par le moteur : on garde ici la dernière position choisie.
  const [eq, setEq] = useState<number[][]>(() => STEMS().map(() => [0.5, 0.5, 0.5]));
  const drop = useDeckDrop(d);
  const st = info?.stems;
  const names = STEMS();
  const solo = (i: number) => deck(d, { t: 'stemSolo', stem: i, on: ((solos >> i) & 1) === 0 });
  const only = (m: number) => names.forEach((_, i) => deck(d, { t: 'stemMute', stem: i, on: ((m >> i) & 1) === 0 }));
  const bus: BusId = { kind: 'stem', index: d };
  return (
    <section ref={drop} className="panel stem-deck" style={style} data-files={`deck:${d}`}>
      <header>
        <b className="deck-no">{d + 1}</b>
        <span className="grow"><strong>{info?.track?.title ?? tr('Aucun morceau', 'No track')}</strong><small>{info?.track?.artist}</small></span>
        {st?.state === 'ready' && <span className="chip" title={st.backend}>{st.model}</span>}
        {info?.track && !loaded && st?.state !== 'working' && <Btn className="primary" onClick={() => void run({ op: 'stemsStart', deck: d })}>{tr('Séparer', 'Separate')}</Btn>}
        {loaded && (
          <>
            <Btn small onClick={() => only(0b00001)}>{tr('Acapella', 'Acapella')}</Btn>
            <Btn small onClick={() => only(0b11110)}>{tr('Instrumental', 'Instrumental')}</Btn>
            <Btn small onClick={() => only(0b00010)}>{tr('Batterie seule', 'Drums only')}</Btn>
            <Btn small onClick={() => {
              only(0b11111);
              names.forEach((_, i) => {
                deck(d, { t: 'stemGain', stem: i, gain: 1 });
                deck(d, { t: 'stemSolo', stem: i, on: false });
              });
            }}>{tr('Tout remettre', 'Reset')}</Btn>
          </>
        )}
      </header>
      {st?.state === 'working' && <div className="progress"><i style={{ width: `${st.progress * 100}%` }} /><span>{tr('Séparation en cours', 'Separating')} {percent(st.progress)}</span></div>}
      {st?.state === 'failed' && <p className="result">{st.message} <button type="button" className="link" onClick={() => openSettings('stems')}>{tr('Réglages des stems', 'Stem settings')}</button></p>}
      {loaded ? (
        <div className="stem-cols">
          {names.map((n, i) => {
            const off = ((mutes >> i) & 1) === 1;
            const alone = ((solos >> i) & 1) === 1;
            return (
              <div className={cx('stem-col', off && 'off')} key={n} style={{ '--stem': STEM_COLORS[i], '--ink': STEM_COLORS[i] } as React.CSSProperties}>
                <button type="button" className={cx('stem-key', off && 'off')} aria-pressed={!off} onClick={() => deck(d, { t: 'stemMute', stem: i, on: !off })}>{n}</button>
                <div className="stem-mix">
                  <div>
                    {([2, 1, 0] as const).map((band) => (
                      <Knob key={band} size={30} value={eq[i]?.[band] ?? 0.5} reset={0.5} label={[tr('Grave', 'Low'), tr('Médium', 'Mid'), tr('Aigu', 'High')][band] ?? ''} format={(v) => db(linToDb(eqGain(v)))} onChange={(v) => {
                        setEq(eq.map((r, k) => (k === i ? r.map((x, b) => (b === band ? v : x)) : r)));
                        deck(d, { t: 'stemEq', stem: i, band, gain: eqGain(v) });
                      }} />
                    ))}
                  </div>
                  <Fader value={eqKnob(gains[i] ?? 1)} reset={0.5} ticks={10} label={tr(`Niveau ${n}`, `${n} level`)} format={(v) => db(linToDb(eqGain(v)))} onChange={(v) => deck(d, { t: 'stemGain', stem: i, gain: eqGain(v) })} />
                </div>
                <div className="line">
                  <Btn small on={alone} onClick={() => solo(i)}>Solo</Btn>
                  <Btn small on={((mask >> i) & 1) === 1} title={tr('Envoyer ce stem dans la chaîne d’effets des stems', 'Send this stem to the stem effect chain')} onClick={() => deck(d, { t: 'stemFxMask', mask: mask ^ (1 << i) })}>FX</Btn>
                </div>
              </div>
            );
          })}
          <div className="stem-side">
            <Select label={tr('Effet rapide', 'Quick effect')} value={STEM_FX()[fxMode]?.v ?? 'off'} options={STEM_FX()} onChange={(v) => deck(d, { t: 'setStemFx', fx: v })} />
            <FxRack bus={bus} title={tr('Effets des stems', 'Stem effects')} d={d} />
          </div>
        </div>
      ) : st?.state !== 'working' && (
        <Empty title={info?.track ? tr('Morceau pas encore séparé', 'Track not separated yet') : tr('Chargez un morceau', 'Load a track')}>
          <p>{tr('La séparation se fait sur votre ordinateur. Le modèle léger est inclus ; les modèles neuronaux se téléchargent dans les réglages.', 'Separation runs on your computer. The light model is built in; neural models can be downloaded in settings.')}</p>
          <Btn small onClick={() => openSettings('stems')}>{tr('Choisir le modèle', 'Choose a model')}</Btn>
        </Empty>
      )}
      <DeckFoot d={d} />
    </section>
  );
}

export function StemsView() {
  const [pair, setPair] = useState(0);
  return (
    <main className="stage stems-view">
      <div className="waves">{[0, 1].map((d) => <WaveStrip key={d + pair} d={d + pair} />)}</div>
      <div className="stage-foot"><Seg<number> label="Decks" value={pair} options={[{ v: 0, label: 'Decks 1 / 2' }, { v: 2, label: 'Decks 3 / 4' }]} onChange={setPair} /><Crossfader /></div>
      <div className="stage-row">{[0, 1].map((d) => <StemDeck key={d + pair} d={d + pair} />)}</div>
    </main>
  );
}
