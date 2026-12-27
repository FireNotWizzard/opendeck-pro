import { CornerDownLeft, Music } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { actions } from '../lib/actions';
import { bpm, clamp } from '../lib/format';
import { useAsync, useDebounced } from '../lib/hooks';
import { tr } from '../lib/i18n';
import { keyLabel, keyOf } from '../lib/keys';
import { useOverlay } from '../lib/overlay';
import { freeDeck, load } from '../lib/store';
import { call } from '../lib/transport';
import type { Page, Track } from '../lib/types';
import { cx } from '../ui/controls';

const flat = (s: string) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();

/** Note une correspondance : tous les mots doivent y être, le début d'un mot vaut plus. */
export function rank(text: string, query: string): number {
  const t = flat(text);
  let score = 0;
  for (const w of flat(query).split(/\s+/).filter(Boolean)) {
    const i = t.indexOf(w);
    if (i < 0) return 0;
    score += i === 0 ? 4 : /\W/.test(t[i - 1] ?? '') ? 3 : 1;
  }
  return score || 1;
}

type Item = { id: string; label: string; group: string; hint: string; run: () => void; track?: Track };

function Box() {
  const [q, setQ] = useState('');
  const [at, setAt] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const query = useDebounced(q.trim(), 120);
  const [tracks] = useAsync(() => (query.length > 1 ? call<Page>({ op: 'search', query: { text: query, limit: 6 } }) : Promise.resolve(null)), [query]);
  const items = useMemo<Item[]>(() => {
    const cmds = actions().filter((a) => a.id !== 'palette' && a.id !== 'close').map((a) => ({ a, s: rank(`${a.label} ${a.group}`, q) })).filter((x) => x.s > 0);
    if (q.trim()) cmds.sort((x, y) => y.s - x.s);
    return [
      ...(tracks?.tracks ?? []).map((t): Item => ({ id: `t${t.id}`, label: t.title, group: t.artist, hint: [bpm(t.bpm), t.camelot].filter(Boolean).join(' · '), run: () => void load(freeDeck(), t.id), track: t })),
      ...cmds.slice(0, 60).map(({ a }): Item => ({ id: a.id, label: a.label, group: a.group, hint: keyLabel(keyOf(a.id)), run: () => {
        a.run();
        // Une action tenue n'a pas de relâchement au clavier ici : on la termine aussitôt.
        if (a.release) setTimeout(a.release, 120);
      } })),
    ];
  }, [q, tracks]);
  useEffect(() => {
    list.current?.children[at]?.scrollIntoView({ block: 'nearest' });
  }, [at, items]);
  const close = () => useOverlay.setState({ palette: false });
  const go = (i: Item | undefined) => {
    if (!i) return;
    close();
    i.run();
  };
  return (
    <div className="scrim top" onPointerDown={(e) => e.target === e.currentTarget && close()}>
      <div className="palette" role="dialog" aria-modal aria-label={tr('Palette de commandes', 'Command palette')}>
        <input
          autoFocus role="combobox" aria-expanded aria-controls="palette-list" aria-activedescendant={items[at] ? `p-${items[at].id}` : undefined} placeholder={tr('Une action ou un morceau', 'An action or a track')} value={q}
          onChange={(e) => {
            setQ(e.target.value);
            setAt(0);
          }}
          onKeyDown={(e) => {
            const d = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key];
            if (d) setAt((x) => clamp(x + d, 0, Math.max(0, items.length - 1)));
            else if (e.key === 'Enter') go(items[at]);
            else if (e.key === 'Escape') close();
            else return;
            e.preventDefault();
            e.stopPropagation();
          }}
        />
        <div className="palette-list" id="palette-list" role="listbox" ref={list}>
          {items.map((i, k) => (
            <button type="button" key={i.id} id={`p-${i.id}`} role="option" aria-selected={k === at} className={cx(k === at && 'on')} tabIndex={-1} onPointerMove={() => k !== at && setAt(k)} onClick={() => go(i)}>
              {i.track && <Music size={13} />}<span className="grow">{i.label}<small>{i.group}</small></span>{i.hint && <kbd>{i.hint}</kbd>}{k === at && <CornerDownLeft size={13} />}
            </button>
          ))}
          {!items.length && <p className="hint">{tr('Aucun résultat', 'No results')}</p>}
        </div>
      </div>
    </div>
  );
}
export function Palette() {
  const open = useOverlay((s) => s.palette);
  return open ? <Box /> : null;
}
