// Glisser-déposer au pointeur. Le système natif est réservé aux fichiers du bureau, qui
// désactivent le glisser-déposer HTML5 dans la fenêtre sous Windows.
import { useEffect, useRef, type PointerEvent, type RefObject } from 'react';

export type Payload = { kind: 'tracks'; ids: number[]; from: number | null } | { kind: 'crate'; id: number } | { kind: 'queue'; uid: number };
type Handler = { accept: (p: Payload) => boolean; drop: (p: Payload, e: { clientX: number; clientY: number }) => void };
const zones = new WeakMap<Element, Handler>();
let hover: Element | null = null;

function setHover(el: Element | null): void {
  if (el === hover) return;
  hover?.removeAttribute('data-over');
  el?.setAttribute('data-over', '');
  hover = el;
}
function find(x: number, y: number, p: Payload): Element | null {
  let el: Element | null = document.elementFromPoint(x, y);
  for (; el; el = el.parentElement) if (zones.get(el)?.accept(p)) return el;
  return null;
}

/** À brancher sur `onPointerDown` ; ne démarre qu'après 5 px, un clic reste un clic. */
export function startDrag(e: PointerEvent, payload: () => Payload | null, label: () => string): void {
  if (e.button !== 0) return;
  const [x0, y0] = [e.clientX, e.clientY];
  let ghost: HTMLDivElement | null = null;
  let data: Payload | null = null;
  const move = (m: globalThis.PointerEvent) => {
    if (!ghost) {
      if (Math.hypot(m.clientX - x0, m.clientY - y0) < 5) return;
      data = payload();
      if (!data) return end();
      ghost = document.createElement('div');
      ghost.className = 'ghost';
      ghost.textContent = label();
      document.body.append(ghost);
      document.body.classList.add('dragging');
    }
    ghost.style.transform = `translate(${m.clientX + 12}px, ${m.clientY + 10}px)`;
    if (data) setHover(find(m.clientX, m.clientY, data));
  };
  const up = (m: globalThis.PointerEvent) => {
    const z = data && hover ? zones.get(hover) : undefined;
    const d = data;
    end();
    if (z && d) z.drop(d, m);
  };
  const key = (k: KeyboardEvent) => {
    if (k.key === 'Escape') end();
  };
  const end = () => {
    ghost?.remove();
    ghost = null;
    data = null;
    setHover(null);
    document.body.classList.remove('dragging');
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', up);
    window.removeEventListener('pointercancel', end);
    window.removeEventListener('keydown', key);
  };
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', end);
  window.addEventListener('keydown', key);
}

export function useDrop<T extends HTMLElement>(accept: Handler['accept'], drop: Handler['drop']): RefObject<T | null> {
  const ref = useRef<T>(null);
  const h = useRef({ accept, drop });
  useEffect(() => {
    h.current = { accept, drop };
  });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    zones.set(el, { accept: (p) => h.current.accept(p), drop: (p, e) => h.current.drop(p, e) });
    return () => {
      zones.delete(el);
    };
  }, []);
  return ref;
}

/** Fichiers déposés depuis le bureau : zone visée sous le pointeur. */
export const fileZone = (x: number, y: number) => document.elementFromPoint(x, y)?.closest<HTMLElement>('[data-files]')?.dataset.files ?? null;
/** Surligne la zone qui recevrait les fichiers en cours de survol. */
export const hoverFiles = (x: number, y: number) => setHover(document.elementFromPoint(x, y)?.closest('[data-files]') ?? null);
export const endFiles = () => setHover(null);
