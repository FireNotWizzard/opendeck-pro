import { useCallback, useEffect, useRef, useState } from 'react';
import { onFrame } from './engine';
import { fail } from './overlay';

/** Appelle `f` à chaque image, avec toujours la dernière version de la fonction. */
export function useFrame(f: (now: number) => void): void {
  const r = useRef(f);
  useEffect(() => {
    r.current = f;
  });
  useEffect(() => onFrame((n) => r.current(n)), []);
}

/** Résultat d'une lecture asynchrone, relue quand `deps` change ; les réponses périmées sont ignorées. */
export function useAsync<T>(f: () => Promise<T>, deps: readonly unknown[]): [T | null, () => void] {
  const [v, setV] = useState<T | null>(null);
  const [n, setN] = useState(0);
  const fn = useRef(f);
  useEffect(() => {
    fn.current = f;
  });
  const key = JSON.stringify(deps);
  useEffect(() => {
    let live = true;
    fn.current().then((x) => live && setV(x)).catch((e: unknown) => live && fail(e));
    return () => {
      live = false;
    };
  }, [key, n]);
  return [v, useCallback(() => setN((x) => x + 1), [])];
}

/** Taille en pixels d'écran d'un canevas, tenue à jour. */
export function useCanvasSize(onSize?: () => void): (c: HTMLCanvasElement | null) => void {
  const cb = useRef(onSize);
  useEffect(() => {
    cb.current = onSize;
  });
  const obs = useRef<ResizeObserver | null>(null);
  return useCallback((c: HTMLCanvasElement | null) => {
    obs.current?.disconnect();
    if (!c) return;
    const fit = () => {
      const r = Math.min(2, window.devicePixelRatio || 1);
      const [w, h] = [Math.max(1, Math.round(c.clientWidth * r)), Math.max(1, Math.round(c.clientHeight * r))];
      if (c.width !== w || c.height !== h) {
        c.width = w;
        c.height = h;
        cb.current?.();
      }
    };
    obs.current = new ResizeObserver(fit);
    // En pixels physiques, l'observateur voit aussi un changement d'échelle de l'écran à taille de page égale.
    try {
      obs.current.observe(c, { box: 'device-pixel-content-box' });
    } catch {
      obs.current.observe(c);
    }
    fit();
  }, []);
}

export function useDebounced<T>(v: T, ms: number): T {
  const [d, setD] = useState(v);
  useEffect(() => {
    const t = setTimeout(() => setD(v), ms);
    return () => clearTimeout(t);
  }, [v, ms]);
  return d;
}

/**
 * Resserre une barre tant que son contenu dépasse : `data-tight` compte les étapes à appliquer, de 0 à `steps`.
 * Mesurer vaut mieux que des largeurs d'écran fixes : la langue, un contrôleur ou un enregistrement changent la place prise.
 */
export function useFit(steps: number): (el: HTMLElement | null) => (() => void) | undefined {
  return useCallback((el: HTMLElement | null) => {
    if (!el) return undefined;
    const fit = () => {
      for (let n = 0; n <= steps; n++) {
        el.dataset.tight = Array.from({ length: n }, (_, i) => i + 1).join(' ');
        if (el.scrollWidth <= el.clientWidth) return;
      }
    };
    const size = new ResizeObserver(fit);
    const watch = () => {
      size.disconnect();
      size.observe(el);
      for (const c of el.children) if (!c.classList.contains('grow')) size.observe(c);
    };
    const parts = new MutationObserver(watch);
    parts.observe(el, { childList: true });
    watch();
    return () => {
      size.disconnect();
      parts.disconnect();
    };
  }, [steps]);
}
