import { useRef } from 'react';
import { engineState } from '../lib/engine';
import { clamp, linToDb } from '../lib/format';
import { useFrame } from '../lib/hooks';
import type { EngineState } from '../lib/types';
import { cx } from './controls';

/** Vumètre : -48 à 0 dBFS, crête retenue une seconde, niveau moyen en trait si `rms` est donné ; dessiné par transformation CSS, sans re-rendu React. */
export function Meter({ get, rms, horizontal, className }: { get: (e: EngineState) => number; rms?: (e: EngineState) => number; horizontal?: boolean; className?: string }) {
  const bar = useRef<HTMLSpanElement>(null);
  const hold = useRef<HTMLSpanElement>(null);
  const mean = useRef<HTMLSpanElement>(null);
  const st = useRef({ v: 0, peak: 0, at: 0 });
  useFrame((now) => {
    const n = clamp((linToDb(get(engineState())) + 48) / 48, 0, 1);
    if (rms) mean.current?.style.setProperty('--v', clamp((linToDb(rms(engineState())) + 48) / 48, 0, 1).toFixed(3));
    const s = st.current;
    s.v = n > s.v ? n : s.v + (n - s.v) * 0.2;
    if (n >= s.peak || now - s.at > 1000) {
      s.peak = n >= s.peak ? n : s.peak * 0.94;
      if (n >= s.peak) s.at = now;
    }
    bar.current?.style.setProperty('--v', s.v.toFixed(3));
    hold.current?.style.setProperty('--v', s.peak.toFixed(3));
    bar.current?.parentElement?.toggleAttribute('data-hot', n > 0.985);
  });
  return (
    <span className={cx('meter', horizontal && 'h', className)} aria-hidden>
      <span ref={bar} className="meter-bar" />
      <span ref={hold} className="meter-hold" />
      {rms && <span ref={mean} className="meter-rms" />}
    </span>
  );
}
