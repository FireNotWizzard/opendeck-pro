import { useEffect, type CSSProperties } from 'react';
import { Maximize2, Minimize2, X } from 'lucide-react';
import { DOCKS } from './lib/actions';
import { listenFiles } from './lib/files';
import { clamp } from './lib/format';
import { setLang, tr } from './lib/i18n';
import { installKeys, keyLabel, keyOf } from './lib/keys';
import { prefs, setPrefs, usePrefs } from './lib/prefs';
import { setDecks, useApp, useStore } from './lib/store';
import { cx } from './ui/controls';
import { Overlays } from './ui/overlays';
import { AssistantDock } from './views/Assistant';
import { DeckPanel, MiniDeck } from './views/Deck';
import { ProDeck } from './views/ProDeck';
import { DiagnosticsView } from './views/Diagnostics';
import { FxDock } from './views/Fx';
import { JamDock } from './views/Jam';
import { Library } from './views/Library';
import { LiveMeters } from './views/LiveMeters';
import { MicDock } from './views/Mic';
import { Mixer } from './views/Mixer';
import { Palette } from './views/Palette';
import { PatternDock, SamplerDock } from './views/Sampler';
import { PadsView } from './views/Stage';
import { StemsView } from './views/Stems';
import { TimelineView } from './views/Timeline';
import { TopBar } from './views/TopBar';
import { UpdateNotice } from './views/Update';
import { Waves } from './views/Waves';
import { openWelcome } from './views/Welcome';
import './views/Settings';

function resize(e: React.PointerEvent): void {
  if (e.target !== e.currentTarget) return;
  const [y, h] = [e.clientY, prefs().dockHeight];
  const el = e.currentTarget;
  el.setPointerCapture(e.pointerId);
  const move = (m: Event) => setPrefs({ dockHeight: clamp(h + y - (m as PointerEvent).clientY, 180, window.innerHeight * 0.7) });
  el.addEventListener('pointermove', move);
  el.addEventListener('pointerup', () => el.removeEventListener('pointermove', move), { once: true });
}

function Dock() {
  const dock = usePrefs((s) => s.dock);
  const tall = usePrefs((s) => s.tall);
  const lib = dock === 'library';
  const size = tall ? tr('Réafficher les platines', 'Show the decks again') : tr('Agrandir ce panneau', 'Enlarge this panel');
  return (
    <div className="dock">
      <nav className="dock-tabs" role="tablist" aria-label={tr('Panneaux', 'Panels')} onPointerDown={resize}>
        {DOCKS.map((d) => <button type="button" role="tab" aria-selected={dock === d.id} className={cx(dock === d.id && 'on')} key={d.id} onClick={() => setPrefs({ dock: d.id })}>{tr(d.fr, d.en)}</button>)}
        <button type="button" className={cx('icon', tall && 'on')} aria-label={size} aria-pressed={tall} title={`${size} (${keyLabel(keyOf('tall'))})`} onClick={() => setPrefs({ tall: !tall })}>{tall ? <Minimize2 size={14} /> : <Maximize2 size={14} />}</button>
      </nav>
      <div className="dock-body">
        {/* Toujours montée : le contrôleur parcourt la liste même quand un autre panneau est ouvert. */}
        <div className="dock-lib" hidden={!lib}><Library /></div>
        <Panel dock={dock} />
      </div>
    </div>
  );
}

const Panel = ({ dock }: { dock: string }) => (
  <>
    {dock === 'fx' && <FxDock />}
    {dock === 'sampler' && <SamplerDock />}
    {dock === 'pattern' && <PatternDock />}
    {dock === 'jam' && <JamDock />}
    {dock === 'assistant' && <AssistantDock />}
    {dock === 'mic' && <MicDock />}
  </>
);

/** Deux decks compacts, la bibliothèque toujours visible, et les autres panneaux dans une bande au-dessus d'elle. */
function Pro() {
  const dock = usePrefs((s) => s.dock);
  const tall = usePrefs((s) => s.tall);
  const open = dock !== 'library';
  return (
    <main className={cx('pro', open && 'band')}>
      <Waves decks={[0, 1]} />
      {tall ? <div className="minis"><MiniDeck d={0} /><MiniDeck d={1} /></div> : <div className="pro-decks"><ProDeck d={0} /><Mixer /><ProDeck d={1} /></div>}
      {open && (
        <section className="pro-band">
          <header role="tablist" aria-label={tr('Panneaux', 'Panels')}>
            {DOCKS.filter((d) => d.id !== 'library').map((d) => <button type="button" role="tab" key={d.id} aria-selected={dock === d.id} className={cx(dock === d.id && 'on')} onClick={() => setPrefs({ dock: d.id })}>{tr(d.fr, d.en)}</button>)}
            <span className="grow" />
            <button type="button" className="icon" aria-label={tr('Fermer le panneau', 'Close the panel')} onClick={() => setPrefs({ dock: 'library' })}><X size={14} /></button>
          </header>
          <div><Panel dock={dock} /></div>
        </section>
      )}
      <Library pro />
    </main>
  );
}

function Decks({ four }: { four: boolean }) {
  const tall = usePrefs((s) => s.tall);
  if (tall) {
    return (
      <main className="tall">
        <Waves decks={four ? [2, 0, 1, 3] : [0, 1]} />
        <div className="minis">{(four ? [0, 1, 2, 3] : [0, 1]).map((d) => <MiniDeck key={d} d={d} />)}</div>
        <Dock />
      </main>
    );
  }
  return (
    <main>
      <Waves decks={four ? [2, 0, 1, 3] : [0, 1]} />
      <div className={cx('decks', four && 'four')}>
        <div className="side"><DeckPanel d={0} compact={four} />{four && <DeckPanel d={2} compact />}</div>
        <Mixer four={four} />
        <div className="side"><DeckPanel d={1} compact={four} />{four && <DeckPanel d={3} compact />}</div>
      </div>
      <Dock />
    </main>
  );
}

function View() {
  const layout = usePrefs((s) => s.layout);
  const background = <div hidden><Library /></div>;
  switch (layout) {
    case 'pro': return <Pro />;
    case 'pads': return <><PadsView />{background}</>;
    case 'stems': return <><StemsView />{background}</>;
    case 'diag': return <><DiagnosticsView />{background}</>;
    case 'timeline': return <TimelineView><Library /></TimelineView>;
    case 'prep': return <main className="prep"><Waves decks={[0]} /><DeckPanel d={0} compact /><Library prep /></main>;
    default: return <Decks four={layout === 'four'} />;
  }
}

export function App() {
  const lang = useApp((a) => a.settings.lang);
  const online = useStore((s) => s.online);
  const { layout, day, colors, vertical, laptop, dockHeight } = usePrefs();
  setLang(lang);
  useEffect(installKeys, []);
  useEffect(listenFiles, []);
  useEffect(() => {
    if (!prefs().welcomed) openWelcome();
  }, []);
  useEffect(() => setDecks({ four: 4, prep: 1 }[layout as string] ?? 2), [layout]);
  useEffect(() => {
    document.documentElement.dataset.theme = day ? 'day' : 'night';
  }, [day]);
  return (
    <div key={lang} className={cx('app', `view-${layout}`, vertical && 'waves-v', laptop && 'laptop')} style={{ '--deck-1': colors[0], '--deck-2': colors[1], '--deck-3': colors[2], '--deck-4': colors[3], '--dock': `${dockHeight}px` } as CSSProperties}>
      <TopBar />
      {!online && <div className="offline" role="alert">{tr('Moteur injoignable, nouvelle tentative en cours', 'Engine unreachable, retrying')}</div>}
      <View />
      <LiveMeters />
      <UpdateNotice />
      <Overlays />
      <Palette />
    </div>
  );
}
