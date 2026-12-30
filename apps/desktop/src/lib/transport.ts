// Lien avec le cœur : commandes Tauri dans l'application, serveur local dans un navigateur.
import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import type { AppEvent } from './types';

export type Request = { op: string; [k: string]: unknown };
export type BlobRequest =
  | { blob: 'waveform'; id: number; overview?: boolean }
  | { blob: 'cover'; id: number }
  | { blob: 'sourceCover'; source: string; reference: string }
  | { blob: 'video' | 'cdg'; deck: number };

export const native = isTauri();

export async function call<T = null>(request: Request): Promise<T> {
  if (native) return invoke<T>('call', { request });
  const r = await fetch('/api/call', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(request),
  });
  if (!r.ok) throw new Error((await r.text()) || `HTTP ${r.status}`);
  return (await r.json()) as T;
}

export interface BootStep { id: string; state: 'wait' | 'run' | 'done' | 'warn'; detail: string; ms: number }
export interface BootView { lang: 'fr' | 'en' | null; ready: boolean; error: string | null; steps: BootStep[]; ms: number }

/** Avancement du démarrage : répond avant tout le reste. */
export async function bootView(): Promise<BootView> {
  if (native) return invoke<BootView>('boot');
  const r = await fetch('/api/boot');
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  return (await r.json()) as BootView;
}
/** Nouvel essai après un démarrage impossible. */
export const relaunch = () => (native ? void invoke('relaunch') : location.reload());

export async function blob(request: BlobRequest): Promise<ArrayBuffer | null> {
  if (native) {
    const b = await invoke<ArrayBuffer>('blob', { request });
    return b.byteLength ? b : null;
  }
  const r = await fetch('/api/blob', { method: 'POST', body: JSON.stringify(request) });
  if (r.status === 204) return null;
  if (!r.ok) throw new Error((await r.text()) || `HTTP ${r.status}`);
  return r.arrayBuffer();
}

/** S'abonne aux événements ; `online` signale les coupures du serveur de développement. */
export function subscribe(on: (e: AppEvent) => void, online: (up: boolean) => void): () => void {
  if (native) {
    const ch = new Channel<AppEvent>();
    ch.onmessage = on;
    void invoke('subscribe', { channel: ch }).then(() => online(true), () => online(false));
    return () => {
      ch.onmessage = () => undefined;
    };
  }
  let ws: WebSocket | null = null;
  let timer = 0;
  let closed = false;
  const open = () => {
    ws = new WebSocket(`ws://${location.host}/api/events`);
    ws.onopen = () => online(true);
    ws.onmessage = (m) => on(JSON.parse(String(m.data)) as AppEvent);
    ws.onclose = () => {
      if (closed) return;
      online(false);
      timer = window.setTimeout(open, 1_000);
    };
  };
  open();
  return () => {
    closed = true;
    clearTimeout(timer);
    ws?.close();
  };
}
