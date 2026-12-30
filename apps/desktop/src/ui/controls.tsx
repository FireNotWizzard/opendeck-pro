import { useEffect, useRef, useState, type ButtonHTMLAttributes, type CSSProperties, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode } from 'react';
import { clamp } from '../lib/format';
import { keyLabel, keyOf } from '../lib/keys';
import { usePrefs } from '../lib/prefs';

export const cx = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(' ');

interface BtnProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  on?: boolean;
  tone?: 'deck' | 'danger' | 'ok' | 'plain';
  small?: boolean;
  /** Action clavier associée : affichée en Mode Laptop et dans l'infobulle. */
  action?: string;
  /** Jeu : part à l'appui, sans attendre le relâchement. Le clic ne reste que pour le clavier et les lecteurs d'écran. */
  press?: () => void;
}
export function Btn({ on, tone, small, action, press, className, title, children, ...p }: BtnProps) {
  const laptop = usePrefs((s) => s.laptop);
  const key = action ? keyLabel(keyOf(action)) : '';
  return (
    <button
      type="button"
      {...p}
      {...(press && {
        onPointerDown: (e: PointerEvent) => e.button === 0 && press(),
        // `detail` compte les clics de la souris : zéro quand le bouton est actionné autrement.
        onClick: (e: MouseEvent) => e.detail === 0 && press(),
      })}
      aria-pressed={on}
      title={[title, key && `(${key})`].filter(Boolean).join(' ') || undefined}
      className={cx('btn', on && 'on', small && 'small', tone && `tone-${tone}`, className)}
    >
      {children}
      {laptop && key && <kbd>{key}</kbd>}
    </button>
  );
}

/** Bouton tenu : enfoncé puis relâché, à la souris, au doigt ou au clavier. */
export function Hold({ onDown, onUp, ...p }: Omit<BtnProps, 'onClick' | 'press'> & { onDown: (e?: PointerEvent) => void; onUp: () => void }) {
  const held = useRef(false);
  const down = (e?: PointerEvent) => {
    if (held.current) return;
    held.current = true;
    onDown(e);
  };
  const up = () => {
    if (!held.current) return;
    held.current = false;
    onUp();
  };
  const upRef = useRef(up);
  useEffect(() => {
    upRef.current = up;
  });
  // Démontage pendant l'appui (changement de vue) : on relâche.
  useEffect(() => () => upRef.current(), []);
  return (
    <Btn
      {...p}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        down(e);
      }}
      onPointerUp={up}
      onPointerCancel={up}
      onLostPointerCapture={up}
      onKeyDown={(e) => {
        if ((e.key === ' ' || e.key === 'Enter') && !e.repeat) {
          e.preventDefault();
          down();
        }
      }}
      onKeyUp={(e) => {
        if (e.key === ' ' || e.key === 'Enter') up();
      }}
    />
  );
}

interface RangeProps {
  value: number;
  min?: number;
  max?: number;
  /** Valeur rétablie au double-clic. */
  reset?: number;
  step?: number;
  label: string;
  format?: (v: number) => string;
  onChange: (v: number) => void;
  disabled?: boolean;
}

/** Valeur affichée : celle de la main pendant le geste, celle du moteur le reste du temps. */
function useGesture(value: number): [number, (v: number | null) => void] {
  const [local, setLocal] = useState<number | null>(null);
  const timer = useRef(0);
  const set = (v: number | null) => {
    clearTimeout(timer.current);
    if (v === null) timer.current = window.setTimeout(() => setLocal(null), 180);
    else setLocal(v);
  };
  useEffect(() => () => clearTimeout(timer.current), []);
  return [local ?? value, set];
}

function useKeys({ value, min = 0, max = 1, step, onChange: change, reset }: RangeProps) {
  const last = useRef({ v: 0, at: -Infinity });
  return (e: KeyboardEvent) => {
    const s = step ?? (max - min) / 50;
    // Le moteur répond avec un léger retard : une rafale de touches part de la dernière valeur envoyée.
    const from = performance.now() - last.current.at < 300 ? last.current.v : value;
    const onChange = (v: number) => {
      last.current = { v, at: performance.now() };
      change(v);
    };
    const d = { ArrowUp: s, ArrowRight: s, ArrowDown: -s, ArrowLeft: -s, PageUp: s * 5, PageDown: -s * 5 }[e.key];
    if (d !== undefined) onChange(clamp(from + d, min, max));
    else if (e.key === 'Home') onChange(min);
    else if (e.key === 'End') onChange(max);
    else if (e.key === 'Backspace' && reset !== undefined) onChange(reset);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
}

const arc = (r: number, a: number, b: number) => {
  const p = (t: number) => [20 + r * Math.sin(t), 20 - r * Math.cos(t)] as const;
  const [x0, y0] = p(a);
  const [x1, y1] = p(b);
  return `M${x0.toFixed(2)} ${y0.toFixed(2)}A${r} ${r} 0 ${Math.abs(b - a) > Math.PI ? 1 : 0} ${b > a ? 1 : 0} ${x1.toFixed(2)} ${y1.toFixed(2)}`;
};
const SWEEP = Math.PI * 0.75;

export function Knob(p: RangeProps & { size?: number; children?: ReactNode; className?: string }) {
  const { min = 0, max = 1, reset, label, format, onChange, size = 38, children, className, disabled } = p;
  const [v, hold] = useGesture(p.value);
  const keys = useKeys(p);
  const drag = useRef<{ y: number; x: number; v: number } | null>(null);
  const n = clamp((v - min) / (max - min), 0, 1);
  const a = -SWEEP + n * SWEEP * 2;
  const zero = -SWEEP + clamp(((reset ?? min) - min) / (max - min), 0, 1) * SWEEP * 2;
  const text = format?.(v) ?? v.toFixed(2);
  const set = (x: number) => {
    hold(x);
    onChange(x);
  };
  return (
    <div className={cx('knob', className)} data-disabled={disabled || undefined}>
      <svg
        viewBox="0 0 40 40" width={size} height={size} role="slider" tabIndex={0} aria-label={label} aria-valuemin={min} aria-valuemax={max}
        aria-valuenow={Number(v.toFixed(3))} aria-valuetext={text}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          e.currentTarget.focus({ preventScroll: true });
          drag.current = { x: e.clientX, y: e.clientY, v };
          hold(v);
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (!d) return;
          // Maj : réglage fin.
          const k = (e.shiftKey ? 900 : 170) / (max - min);
          const x = clamp(d.v + (d.y - e.clientY + (e.clientX - d.x) * 0.5) / k, min, max);
          drag.current = { x: e.clientX, y: e.clientY, v: x };
          // Léger cran au neutre : l'égaliseur se remet à plat sans viser.
          const near = reset !== undefined && Math.abs(x - reset) < (max - min) * 0.015;
          set(near ? reset : x);
        }}
        onPointerUp={() => {
          drag.current = null;
          hold(null);
        }}
        onPointerCancel={() => {
          drag.current = null;
          hold(null);
        }}
        onDoubleClick={() => reset !== undefined && onChange(reset)}
        onKeyDown={keys}
      >
        <title>{`${label} : ${text}`}</title>
        <path className="track" d={arc(17, -SWEEP, SWEEP)} />
        {Math.abs(a - zero) > 0.02 && <path className="value" d={arc(17, zero, a)} />}
        <circle className="cap" cx="20" cy="20" r="12.5" />
        <line className="hand" x1="20" y1="14.5" x2="20" y2="9.5" transform={`rotate(${(a * 180) / Math.PI} 20 20)`} />
      </svg>
      {children ?? <span className="knob-label">{label}</span>}
    </div>
  );
}

export function Fader(p: RangeProps & { horizontal?: boolean; className?: string; ticks?: number; children?: ReactNode; invert?: boolean }) {
  const { min = 0, max = 1, reset, label, format, onChange, horizontal, className, ticks, children, invert } = p;
  const [v, hold] = useGesture(p.value);
  const keys = useKeys(p);
  const ref = useRef<HTMLDivElement>(null);
  const drag = useRef<number | null>(null);
  const raw = clamp((v - min) / (max - min), 0, 1);
  const n = invert ? 1 - raw : raw;
  const at = (e: PointerEvent) => {
    const r = ref.current?.getBoundingClientRect();
    if (!r) return 0;
    const cap = 11;
    return horizontal ? (e.clientX - r.left - cap) / (r.width - cap * 2) : 1 - (e.clientY - r.top - cap) / (r.height - cap * 2);
  };
  const set = (x: number) => {
    const y = min + clamp(invert ? 1 - x : x, 0, 1) * (max - min);
    const near = reset !== undefined && Math.abs(y - reset) < (max - min) * 0.012;
    const f = near ? reset : y;
    hold(f);
    onChange(f);
  };
  return (
    <div
      ref={ref} className={cx('fader', horizontal && 'h', className)} role="slider" tabIndex={0} aria-label={label} aria-valuemin={min} aria-valuemax={max}
      aria-orientation={horizontal ? 'horizontal' : 'vertical'} aria-valuenow={Number(v.toFixed(3))} aria-valuetext={format?.(v)} title={`${label} : ${format?.(v) ?? v.toFixed(2)}`}
      style={{ '--n': n } as CSSProperties}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        const p0 = at(e);
        // Prise décalée : attraper le bouton ne le fait pas sauter ; cliquer ailleurs l'amène.
        drag.current = Math.abs(p0 - n) < 0.09 ? n - p0 : 0;
        if (drag.current === 0) set(p0);
        else hold(v);
      }}
      onPointerMove={(e) => {
        if (drag.current !== null) set(at(e) + drag.current);
      }}
      onPointerUp={() => {
        drag.current = null;
        hold(null);
      }}
      onPointerCancel={() => {
        drag.current = null;
        hold(null);
      }}
      onDoubleClick={() => reset !== undefined && onChange(reset)}
      onKeyDown={keys}
    >
      {children}
      <span className="rail" />
      {ticks ? <span className="ticks" style={{ '--ticks': ticks } as CSSProperties} /> : null}
      <span className="cap" />
    </div>
  );
}

export function Seg<T extends string | number>({ value, options, onChange, label, className }: {
  value: T | null;
  options: { v: T; label: ReactNode; title?: string }[];
  onChange: (v: T) => void;
  label: string;
  className?: string;
}) {
  return (
    <div className={cx('seg', className)} role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button type="button" key={o.v} role="radio" aria-checked={o.v === value} title={o.title} className={o.v === value ? 'on' : undefined} onClick={() => onChange(o.v)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Switch({ on, onChange, label, hint, disabled }: { on: boolean; onChange: (v: boolean) => void; label: string; hint?: string; disabled?: boolean }) {
  return (
    <label className="switch">
      <input type="checkbox" checked={on} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span className="switch-box" aria-hidden />
      <span>
        {label}
        {hint && <small>{hint}</small>}
      </span>
    </label>
  );
}

export function Select<T extends string | number>({ value, options, onChange, label, className }: {
  value: T;
  options: { v: T; label: string; disabled?: boolean }[];
  onChange: (v: T) => void;
  label: string;
  className?: string;
}) {
  return (
    <select className={cx('select', className)} aria-label={label} value={String(value)} onChange={(e) => {
      const o = options.find((x) => String(x.v) === e.target.value);
      if (o) onChange(o.v);
    }}>
      {options.map((o) => <option key={o.v} value={String(o.v)} disabled={o.disabled}>{o.label}</option>)}
    </select>
  );
}

/** Champ validé à la sortie ou avec Entrée, jamais à chaque frappe. */
export function Field({ value, onCommit, label, type = 'text', placeholder, className, width, min, max, step }: {
  value: string | number;
  onCommit: (v: string) => void;
  label: string;
  type?: 'text' | 'number' | 'password';
  placeholder?: string;
  className?: string;
  width?: number;
  min?: number;
  max?: number;
  step?: number;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft !== null && draft !== String(value)) onCommit(draft);
    setDraft(null);
  };
  return (
    <input
      className={cx('field', className)} aria-label={label} type={type} placeholder={placeholder} min={min} max={max} step={step} style={width ? { width } : undefined}
      autoComplete="off" spellCheck={false} value={draft ?? String(value)} onChange={(e) => setDraft(e.target.value)} onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') e.currentTarget.blur();
        if (e.key === 'Escape') {
          setDraft(null);
          e.stopPropagation();
        }
      }}
    />
  );
}

export function Row({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="row">
      <div className="row-label">
        {label}
        {hint && <small>{hint}</small>}
      </div>
      <div className="row-body">{children}</div>
    </div>
  );
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <strong>{title}</strong>
      {children}
    </div>
  );
}
