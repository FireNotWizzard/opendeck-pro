import { Check, ChevronRight, X } from 'lucide-react';
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { tr } from '../lib/i18n';
import { closeMenu, closeModal, dismissToast, useOverlay, type Ask, type MenuItem } from '../lib/overlay';
import { cx } from './controls';

function MenuList({ items, x, y, sub }: { items: MenuItem[]; x: number; y: number; sub?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x, y });
  const [open, setOpen] = useState<{ i: number; x: number; y: number } | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    // Offset, pas getBoundingClientRect : l'animation d'ouverture réduit la taille mesurée.
    setPos({
      x: Math.max(4, sub && x + el.offsetWidth > innerWidth - 4 ? x - el.offsetWidth * 2 + 8 : Math.min(x, innerWidth - el.offsetWidth - 4)),
      y: Math.max(4, Math.min(y, innerHeight - el.offsetHeight - 4)),
    });
    if (!sub) el.querySelector<HTMLElement>('button:not(:disabled)')?.focus({ preventScroll: true });
  }, [x, y, sub]);
  const child = open && items[open.i]?.items;
  return (
    <>
      <div
        ref={ref} className="menu" role="menu" style={{ left: pos.x, top: pos.y }}
        onKeyDown={(e) => {
          const list = [...(ref.current?.querySelectorAll<HTMLElement>(':scope > button:not(:disabled)') ?? [])];
          const i = list.indexOf(document.activeElement as HTMLElement);
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
            e.preventDefault();
            e.stopPropagation();
            list[(i + (e.key === 'ArrowDown' ? 1 : -1) + list.length) % list.length]?.focus();
          }
        }}
      >
        {items.map((m, i) =>
          m.sep ? (
            <hr key={i} />
          ) : (
            <button
              type="button" role="menuitem" key={i} disabled={m.disabled} className={cx(m.danger && 'danger')} aria-haspopup={m.items ? 'menu' : undefined}
              onPointerEnter={(e) => {
                const r = e.currentTarget.getBoundingClientRect();
                setOpen(m.items ? { i, x: r.right - 2, y: r.top - 5 } : null);
              }}
              onClick={(e) => {
                if (m.items) {
                  const r = e.currentTarget.getBoundingClientRect();
                  setOpen({ i, x: r.right - 2, y: r.top - 5 });
                  return;
                }
                closeMenu();
                m.run?.();
              }}
            >
              <span className="tick">{m.checked && <Check size={13} />}</span>
              <span className="grow">{m.label}</span>
              {m.hint && <kbd>{m.hint}</kbd>}
              {m.items && <ChevronRight size={13} />}
            </button>
          ),
        )}
      </div>
      {child && open && <MenuList key={open.i} items={child} x={open.x} y={open.y} sub />}
    </>
  );
}

function AskBox({ a }: { a: Ask }) {
  const [v, setV] = useState(a.value ?? '');
  const input = useRef<HTMLInputElement & HTMLTextAreaElement>(null);
  const okBtn = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (input.current) input.current.select();
    else okBtn.current?.focus();
  }, []);
  return (
    <div className="scrim top" onPointerDown={(e) => e.target === e.currentTarget && a.done(null)}>
      <form
        className="modal ask" role="alertdialog" aria-label={a.title}
        onSubmit={(e) => {
          e.preventDefault();
          a.done(v);
        }}
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            a.done(null);
          }
        }}
      >
        <h2>{a.title}</h2>
        {a.text && <p>{a.text}</p>}
        {a.kind === 'prompt' && a.multiline && <textarea ref={input} rows={5} value={v} placeholder={a.placeholder} onChange={(e) => setV(e.target.value)} aria-label={a.title} />}
        {a.kind === 'prompt' && !a.multiline && <input ref={input} className="field" value={v} placeholder={a.placeholder} onChange={(e) => setV(e.target.value)} aria-label={a.title} />}
        {a.kind === 'color' && <input type="color" value={v} onChange={(e) => setV(e.target.value)} aria-label={a.title} />}
        <div className="actions">
          <button type="button" className="btn" onClick={() => a.done(null)}>{tr('Annuler', 'Cancel')}</button>
          <button ref={okBtn} type="submit" className={cx('btn primary', a.danger && 'tone-danger')}>{a.ok}</button>
        </div>
      </form>
    </div>
  );
}

export function Modal({ title, children, wide, actions }: { title: string; children: ReactNode; wide?: boolean; actions?: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    ref.current?.focus();
    return () => before?.focus({ preventScroll: true });
  }, []);
  return (
    <div className="scrim" onPointerDown={(e) => e.target === e.currentTarget && closeModal()}>
      <div ref={ref} className={cx('modal', wide && 'wide')} role="dialog" aria-modal aria-label={title} tabIndex={-1}>
        <header>
          <h2>{title}</h2>
          {actions}
          <button type="button" className="icon" aria-label={tr('Fermer', 'Close')} onClick={closeModal}><X size={18} /></button>
        </header>
        <div className="modal-body">{children}</div>
      </div>
    </div>
  );
}

export function Overlays() {
  const { menu, asks, toasts, modal } = useOverlay();
  return (
    <>
      {modal && <div key={modal.key}>{modal.node}</div>}
      {menu && (
        <div className="menu-layer" onPointerDown={(e) => e.target === e.currentTarget && closeMenu()} onContextMenu={(e) => {
          e.preventDefault();
          closeMenu();
        }}>
          <MenuList key={`${menu.x},${menu.y}`} items={menu.items} x={menu.x} y={menu.y} />
        </div>
      )}
      {asks.map((a, i) => <AskBox key={i} a={a} />)}
      <div className="toasts" role="status" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className={cx('toast', t.level)}>
            <span>{t.text}</span>
            {t.action && (
              <button type="button" className="btn small" onClick={() => {
                t.action?.run();
                dismissToast(t.id);
              }}>{t.action.label}</button>
            )}
            <button type="button" className="icon" aria-label={tr('Fermer', 'Dismiss')} onClick={() => dismissToast(t.id)}><X size={14} /></button>
          </div>
        ))}
      </div>
    </>
  );
}
