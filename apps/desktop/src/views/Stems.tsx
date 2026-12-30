import { useState } from 'react';
import { deck, send, useDeck } from '../lib/engine';
import { db, eqGain, eqKnob, linToDb, percent } from '../lib/format';
import { tr } from '../lib/i18n';
import { STEMS } from '../lib/names';
import { ALL, DRUMS, INSTRUMENTAL, VOCALS, deckLabel, give, holder, only, present, type Holder } from '../lib/stems';
import { run, useApp } from '../lib/store';
import { STEM_COLORS, useDeckStyle } from '../lib/theme';
import type { BusId, StemFx, StemListen } from '../lib/types';
import { openSettings } from '../lib/actions';
import { Btn, Empty, Fader, Knob, Seg, Select, cx } from '../ui/controls';
import { StemEngine } from '../ui/StemEngine';
import { DeckFoot, useDeckDrop } from './Deck';
import { WaveStrip } from './Waves';
import { FxRack } from './Fx';
import { Crossfader } from './Mixer';

const STEM_FX = (): { v: StemFx; label: string }[] => [
  { v: 'off', label: tr('Effet rapide : aucun', 'Quick effect: none') }, { v: 'vocalEcho', label: tr('Écho de voix', 'Vocal echo') }, { v: 'instrumentalEcho', label: tr('Écho instrumental', 'Instrumental echo') },
  { v: 'instrumentalBraker', label: tr('Frein instrumental', 'Instrumental brake') }, { v: 'drumsEcho', label: tr('Écho de batterie', 'Drum echo') },
];

/** Compare à l'oreille le fichier d'origine et la somme des stems, au même niveau et au même instant. */
function Compare({ d }: { d: number }) {
  const listen = useDeck(d, (s) => s.stemListen);
  const pick = (mode: StemListen, on: boolean) => deck(d, { t: 'setStemListen', mode: on ? 'auto' : mode });
  return (
    <span className="ab" role="group" aria-label={tr('Écoute comparée', 'A/B listening')}>
      <Btn small on={listen === 1} title={tr('Écouter le morceau d’origine', 'Listen to the original track')} onClick={() => pick('original', listen === 1)}><b>A</b> {tr('Original', 'Original')}</Btn>
      <Btn small on={listen === 2} title={tr('Écouter la somme des stems', 'Listen to the sum of the stems')} onClick={() => pick('sum', listen === 2)}><b>B</b> {tr('Somme', 'Sum')}</Btn>
    </span>
  );
}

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
  const stems = present(st?.parts ?? 0);
  const drums = stems.some((s) => s.i === 1);
  const effects = STEM_FX().filter((f) => drums || f.v !== 'drumsEcho');
  const working = st?.state === 'working';
  const bus: BusId = { kind: 'stem', index: d };
  return (
    <section ref={drop} className="panel stem-deck" style={style} data-files={`deck:${d}`}>
      <header>
        <b className="deck-no">{d + 1}</b>
        <span className="grow"><strong>{info?.track?.title ?? tr('Aucun morceau', 'No track')}</strong><small>{info?.track?.artist}</small></span>
        {info?.track && !loaded && !working && <Btn className="primary" onClick={() => void run({ op: 'stemsStart', deck: d })}>{tr('Séparer', 'Separate')}</Btn>}
        {loaded && (
          <>
            <Btn small onClick={() => send(...only(d, VOCALS))}>Acapella</Btn>
            <Btn small onClick={() => send(...only(d, INSTRUMENTAL))}>Instrumental</Btn>
            {drums && <Btn small onClick={() => send(...only(d, DRUMS))}>{tr('Batterie seule', 'Drums only')}</Btn>}
            <Btn small onClick={() => {
              send(...only(d, ALL));
              STEMS().forEach((_, i) => {
                deck(d, { t: 'stemGain', stem: i, gain: 1 });
                deck(d, { t: 'stemSolo', stem: i, on: false });
                ([0, 1, 2] as const).forEach((band) => deck(d, { t: 'stemEq', stem: i, band, gain: 1 }));
              });
              deck(d, { t: 'setStemListen', mode: 'auto' });
              setEq(STEMS().map(() => [0.5, 0.5, 0.5]));
            }}>{tr('Tout remettre', 'Reset')}</Btn>
          </>
        )}
      </header>
      {st && loaded && <div className="stem-about"><span className={cx('stem-engine', st.ai && 'ai')} data-testid={`stem-engine-${d}`}>{deckLabel(st)}</span><Compare d={d} /></div>}
      {working && <div className="progress"><i style={{ width: `${st.progress * 100}%` }} /><span>{tr('Séparation en cours', 'Separating')} {percent(st.progress)}</span></div>}
      {st?.message && st.state !== 'missing' && <p className="result">{st.message} <button type="button" className="link" onClick={() => openSettings('stems')}>{tr('Réglages des stems', 'Stem settings')}</button></p>}
      {loaded ? (
        <div className="stem-cols" style={{ '--stems': stems.length } as React.CSSProperties}>
          {stems.map(({ i, name: n }) => {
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
                  <Btn small on={alone} onClick={() => deck(d, { t: 'stemSolo', stem: i, on: !alone })}>Solo</Btn>
                  <Btn small on={((mask >> i) & 1) === 1} title={tr('Envoyer ce stem dans la chaîne d’effets des stems', 'Send this stem to the stem effect chain')} onClick={() => deck(d, { t: 'stemFxMask', mask: mask ^ (1 << i) })}>FX</Btn>
                </div>
              </div>
            );
          })}
          <div className="stem-side">
            <Select label={tr('Effet rapide', 'Quick effect')} value={STEM_FX()[fxMode]?.v ?? 'off'} options={effects} onChange={(v) => deck(d, { t: 'setStemFx', fx: v })} />
            <FxRack bus={bus} title={tr('Effets des stems', 'Stem effects')} d={d} />
          </div>
        </div>
      ) : !working && (
        <Empty title={info?.track ? tr('Morceau pas encore séparé', 'Track not separated yet') : tr('Chargez un morceau', 'Load a track')}>
          <p>{tr('La séparation se fait sur votre ordinateur, avec un modèle d’intelligence artificielle à télécharger une fois. Sans modèle, rien n’est séparé.', 'Separation runs on your computer, with an AI model to download once. Without a model, nothing is separated.')}</p>
          {info?.track && <StemEngine onlyMissing />}
          <Btn small onClick={() => openSettings('stems')}>{tr('Choisir le modèle', 'Choose a model')}</Btn>
        </Empty>
      )}
      <DeckFoot d={d} />
    </section>
  );
}

/** Qui joue chaque stem, d'un deck à l'autre : la voix de l'un sur l'instrumental de l'autre en un clic. */
function StemSwap({ a, b }: { a: number; b: number }) {
  const [ma, mb] = [useDeck(a, (s) => s.stemMutes), useDeck(b, (s) => s.stemMutes)];
  const both = [useDeck(a, (s) => s.stemsLoaded), useDeck(b, (s) => s.stemsLoaded)].every(Boolean);
  const [pa, pb] = [useApp((s) => s.decks[a]?.stems.parts ?? 0), useApp((s) => s.decks[b]?.stems.parts ?? 0)];
  // Seuls les stems présents des deux côtés s'échangent.
  const stems = both ? present(pa).filter((s) => present(pb).some((o) => o.i === s.i)) : [];
  return (
    <div className="stem-swap" role="group" aria-label="StemSwap">
      <b>StemSwap</b>
      {!both && <small>{tr('Séparez les deux morceaux pour échanger leurs stems.', 'Separate both tracks to swap their stems.')}</small>}
      {stems.map(({ i, name }) => (
        <span key={i} style={{ '--stem': STEM_COLORS[i] } as React.CSSProperties}>
          <small>{name}</small>
          <Seg<Holder> label={name} value={holder(ma, mb, i)} options={[{ v: 'a', label: String(a + 1) }, { v: 'both', label: `${a + 1}+${b + 1}` }, { v: 'b', label: String(b + 1) }]} onChange={(to) => send(...give(a, b, i, to))} />
        </span>
      ))}
    </div>
  );
}

export function StemsView() {
  const [pair, setPair] = useState(0);
  return (
    <main className="stage stems-view">
      <div className="waves">{[0, 1].map((d) => <WaveStrip key={d + pair} d={d + pair} />)}</div>
      <div className="stage-foot"><Seg<number> label="Decks" value={pair} options={[{ v: 0, label: 'Decks 1 / 2' }, { v: 2, label: 'Decks 3 / 4' }]} onChange={setPair} /><Crossfader /></div>
      <div className="stem-bar"><StemEngine /><StemSwap a={pair} b={pair + 1} /></div>
      <div className="stage-row">{[0, 1].map((d) => <StemDeck key={d + pair} d={d + pair} />)}</div>
    </main>
  );
}
