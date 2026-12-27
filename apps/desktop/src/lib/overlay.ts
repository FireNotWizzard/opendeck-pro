// Boîtes de dialogue, menus et avis : un seul endroit, appelable de partout.
import { create } from 'zustand';
import type { ReactNode } from 'react';
import { native } from './transport';
import { tr } from './i18n';

export interface MenuItem {
  label: string;
  run?: () => void;
  hint?: string;
  danger?: boolean;
  disabled?: boolean;
  checked?: boolean;
  items?: MenuItem[];
  sep?: boolean;
}
export interface Toast {
  id: number;
  level: 'info' | 'success' | 'warning' | 'error';
  text: string;
  action?: { label: string; run: () => void };
}
export interface Ask {
  kind: 'confirm' | 'prompt' | 'color';
  title: string;
  text?: string;
  value?: string;
  placeholder?: string;
  multiline?: boolean;
  ok: string;
  danger?: boolean;
  done: (v: string | null) => void;
}
interface Overlay {
  menu: { x: number; y: number; items: MenuItem[] } | null;
  asks: Ask[];
  toasts: Toast[];
  modal: { key: string; node: ReactNode } | null;
  palette: boolean;
}
export const useOverlay = create<Overlay>(() => ({ menu: null, asks: [], toasts: [], modal: null, palette: false }));
const { setState: set, getState: get } = useOverlay;

export const openMenu = (e: { clientX: number; clientY: number; preventDefault: () => void }, items: MenuItem[]) => {
  e.preventDefault();
  set({ menu: { x: e.clientX, y: e.clientY, items } });
};
export const menuUnder = (el: HTMLElement, items: MenuItem[]) => {
  const r = el.getBoundingClientRect();
  set({ menu: { x: r.left, y: r.bottom + 4, items } });
};
export const closeMenu = () => set({ menu: null });
export const openModal = (key: string, node: ReactNode) => set({ modal: { key, node } });
export const closeModal = () => set({ modal: null });

let nextId = 1;
export function toast(level: Toast['level'], text: string, action?: Toast['action']): void {
  const id = nextId++;
  // Le même message répété ne s'empile pas.
  set({ toasts: [...get().toasts.filter((t) => t.text !== text), { id, level, text, action }].slice(-4) });
  setTimeout(() => dismissToast(id), action ? 12_000 : level === 'error' ? 9_000 : 5_000);
}
export const dismissToast = (id: number) => set({ toasts: get().toasts.filter((t) => t.id !== id) });
export const fail = (e: unknown) => toast('error', e instanceof Error ? e.message : String(e));

function ask(a: Omit<Ask, 'done'>): Promise<string | null> {
  return new Promise((done) => {
    const item: Ask = {
      ...a,
      done: (v) => {
        set({ asks: get().asks.filter((x) => x !== item) });
        done(v);
      },
    };
    set({ asks: [...get().asks, item] });
  });
}
export const confirm = async (title: string, text: string, ok: string, danger = true) =>
  (await ask({ kind: 'confirm', title, text, ok, danger })) !== null;
export const prompt = (title: string, value = '', o: { text?: string; ok?: string; placeholder?: string; multiline?: boolean } = {}) =>
  ask({ kind: 'prompt', title, value, ok: o.ok ?? tr('Valider', 'OK'), ...o });
export const askColor = (title: string, value: string) => ask({ kind: 'color', title, value, ok: tr('Appliquer', 'Apply') });

export interface Pick {
  title: string;
  folder?: boolean;
  exts?: string[];
  multiple?: boolean;
}
const AUDIO = ['mp3', 'flac', 'wav', 'aif', 'aiff', 'm4a', 'mp4', 'aac', 'alac', 'ogg', 'oga', 'opus', 'mkv', 'webm'];
export const audioExts = AUDIO;

/** Sélecteur du système dans l'application ; dans un navigateur, saisie du chemin (il ne donne pas accès au disque). */
export async function pick(o: Pick): Promise<string[]> {
  if (native) {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const r = await open({
      title: o.title,
      directory: o.folder ?? false,
      multiple: o.multiple ?? false,
      filters: o.exts ? [{ name: o.title, extensions: o.exts }] : undefined,
    });
    return r === null ? [] : Array.isArray(r) ? r : [r];
  }
  const v = await prompt(o.title, '', {
    text: o.folder ? tr('Chemin complet du dossier', 'Full folder path') : tr('Chemin complet, un par ligne', 'Full path, one per line'),
    multiline: o.multiple,
    placeholder: '/home/…',
  });
  return (v ?? '').split('\n').map((s) => s.trim()).filter(Boolean);
}

export async function pickSave(title: string, name: string, ext: string): Promise<string | null> {
  if (native) {
    const { save } = await import('@tauri-apps/plugin-dialog');
    return save({ title, defaultPath: name, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
  }
  return prompt(title, '', { text: tr(`Chemin complet du fichier .${ext}`, `Full path of the .${ext} file`), placeholder: `/home/…/${name}` });
}
