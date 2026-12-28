// Mise à jour de l'application. Rien n'est demandé à GitHub sans l'accord donné une fois par l'utilisateur.
import { Channel, invoke } from '@tauri-apps/api/core';
import { create } from 'zustand';
import { tr } from './i18n';
import { closeModal, fail, toast } from './overlay';
import { flushPrefs, prefs, setPrefs } from './prefs';
import { native } from './transport';

export interface Release {
  version: string;
  notes: string;
}
interface Update {
  step: 'idle' | 'checking' | 'offer' | 'download' | 'ready' | 'install';
  release: Release | null;
  /** Part déjà téléchargée, de 0 à 1. */
  progress: number;
  hidden: boolean;
}
export const useUpdate = create<Update>(() => ({ step: 'idle', release: null, progress: 0, hidden: false }));
const { setState: set, getState: get } = useUpdate;

export const hideUpdate = () => set({ hidden: true });

/** `asked` : demandé par l'utilisateur, qui attend alors une réponse même s'il n'y a rien de nouveau. */
export async function checkUpdate(asked: boolean): Promise<void> {
  if (get().step === 'idle') {
    set({ step: 'checking' });
    try {
      const release = await invoke<Release | null>('update_check');
      set({ step: release ? 'offer' : 'idle', release, progress: 0 });
    } catch (e) {
      set({ step: 'idle' });
      if (asked) fail(e);
      return;
    }
  }
  if (!asked) return;
  if (get().step === 'idle') toast('success', tr('Vous avez la dernière version', 'You have the latest version'));
  else if (get().step !== 'checking') {
    set({ hidden: false });
    closeModal();
  }
}

/** Télécharge puis installe. L'application redémarre d'elle-même, sauf si la musique joue. */
export async function installUpdate(): Promise<void> {
  const ready = get().step === 'ready';
  if (!ready && get().step !== 'offer') return;
  set({ step: ready ? 'install' : 'download', progress: 0 });
  const progress = new Channel<number>();
  progress.onmessage = (p) => set({ progress: p, step: p >= 1 ? 'install' : 'download' });
  try {
    await flushPrefs();
    if (!(await invoke<boolean>('update_install', { progress }))) set({ step: 'ready', hidden: false });
  } catch (e) {
    set({ step: 'offer', hidden: false });
    fail(e);
  }
}

let started = false;
/** Une seule recherche par démarrage, si l'utilisateur l'a acceptée. */
export function startUpdates(): void {
  if (!native || started || prefs().updates !== 'on') return;
  started = true;
  void checkUpdate(false);
}

export function allowUpdates(on: boolean): void {
  setPrefs({ updates: on ? 'on' : 'off' });
  startUpdates();
}

/** Nouveautés tirées du journal des versions : des titres et des listes, sans HTML ni signes de mise en forme. */
export function parseNotes(text: string): { title: string; items: string[] }[] {
  const out: { title: string; items: string[] }[] = [];
  let open = false;
  for (const line of text.replace(/\*\*|`/g, '').split('\n').map((l) => l.trim())) {
    if (line.startsWith('### ')) out.push({ title: line.slice(4), items: [] });
    else if (line && !line.startsWith('## ')) {
      if (!out.length) out.push({ title: '', items: [] });
      const items = out[out.length - 1]?.items ?? [];
      const last = items.length - 1;
      // Une phrase coupée par la largeur du fichier continue la précédente.
      if (open && !line.startsWith('- ')) items[last] = `${items[last]} ${line}`;
      else items.push(line.replace(/^- /, ''));
      open = true;
      continue;
    }
    open = false;
  }
  return out;
}
