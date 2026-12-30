import { useEffect, useRef, useState } from 'react';
import { sourceName } from '../lib/controllers';
import { useEngine } from '../lib/engine';
import { num, tr } from '../lib/i18n';
import { onEvent, run, useApp } from '../lib/store';
import type { MonitorFrame } from '../lib/types';
import { Switch } from '../ui/controls';
import { labelOf } from './Mapping';

type Control = MonitorFrame['controls'][number];
interface Shown { rows: { id: number; device: string; hex: string }[]; controls: Control[]; rate: number; received: number; queue: number }
const EMPTY: Shown = { rows: [], controls: [], rate: 0, received: 0, queue: 0 };

/** Ce que les contrôleurs envoient, et ce que le son en fait. */
export function MidiMonitor() {
  const on = useApp((a) => a.hardware.monitor);
  const lost = useEngine((e) => e.droppedCmds);
  const [v, setV] = useState(EMPTY);
  const next = useRef({ ...EMPTY, id: 0, map: new Map<string, Control>(), dirty: false });
  useEffect(() => {
    if (!on) return;
    const n = next.current;
    const off = onEvent('monitor', ({ frame: f }) => {
      for (const l of f.lines) n.rows = [{ id: n.id++, device: l.device, hex: l.bytes.map((b) => b.toString(16).padStart(2, '0')).join(' ').toUpperCase() }, ...n.rows].slice(0, 60);
      for (const c of f.controls) {
        const k = JSON.stringify([c.device, c.source, c.action, c.deck]);
        // La dernière commande bougée passe en tête.
        n.map.delete(k);
        n.map.set(k, c);
      }
      [n.rate, n.received, n.queue, n.dirty] = [f.rate, f.received, f.queue, true];
    });
    // Douze rafraîchissements par seconde suffisent à l'œil, même quand mille messages arrivent.
    const t = window.setInterval(() => {
      if (!n.dirty) return;
      n.dirty = false;
      setV({ rows: n.rows, controls: [...n.map.values()].reverse().slice(0, 12), rate: n.rate, received: n.received, queue: n.queue });
    }, 80);
    return () => {
      off();
      clearInterval(t);
      next.current = { ...EMPTY, id: n.id, map: new Map(), dirty: false };
      setV(EMPTY);
    };
  }, [on]);
  return (
    <>
      <Switch on={on} onChange={(x) => void run({ op: 'hwMonitor', on: x })} label={tr('Moniteur MIDI en direct', 'Live MIDI monitor')} />
      {on && (
        <div className="midi-live" data-testid="midi-monitor">
          <div className="midi-stats">
            <span><b>{num(v.rate)}</b>{tr('messages par seconde', 'messages per second')}</span>
            <span><b>{num(v.received)}</b>{tr('reçus', 'received')}</span>
            <span><b>{num(v.queue)}</b>{tr('en attente au pire', 'queued at worst')}</span>
            <span className={lost ? 'wrong' : 'good'}><b>{num(lost)}</b>{tr('perdus', 'dropped')}</span>
          </div>
          {v.controls.length > 0 && (
            <table>
              <thead><tr><th>{tr('Commande', 'Control')}</th><th>{tr('Contrôleur', 'Controller')}</th><th>{tr('Son', 'Sound')}</th><th>{tr('Reprise', 'Takeover')}</th></tr></thead>
              <tbody>{v.controls.map((c) => (
                <tr key={JSON.stringify([c.device, c.source, c.action, c.deck])}>
                  <td>{labelOf(c)}<small>{sourceName(c.source)}</small></td>
                  <td>{num(c.raw * 100, 1)} %</td>
                  <td>{c.dsp === null ? '--' : `${num(c.dsp * 100, 1)} %`}</td>
                  <td className={c.waiting ? 'wrong' : 'good'}>{c.waiting ? tr('en attente', 'waiting') : tr('suit', 'following')}</td>
                </tr>
              ))}</tbody>
            </table>
          )}
          <ol className="raw">{v.rows.map((r) => <li key={r.id}><small>{r.device}</small> {r.hex}</li>)}{!v.rows.length && <li>{tr('Bougez une commande.', 'Move a control.')}</li>}</ol>
        </div>
      )}
    </>
  );
}
