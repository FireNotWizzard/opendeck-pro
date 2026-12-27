// Fichiers déposés depuis le bureau : sur un deck, un pad du sampler, le montage ou la bibliothèque.
import { endFiles, fileZone, hoverFiles } from './drag';
import { fail, toast } from './overlay';
import { job, load, run } from './store';
import { tr } from './i18n';
import { native } from './transport';

export async function dropFiles(paths: string[], zone: string | null): Promise<void> {
  if (!paths.length) return;
  const [kind, a, b] = (zone ?? 'library').split(':');
  try {
    if (kind === 'sampler') {
      const first = Number(b);
      for (const [i, path] of paths.slice(0, 16 - first).entries()) await run({ op: 'samplerLoad', bank: Number(a), slot: first + i, path, track: null });
      return;
    }
    const r = await job<{ files: number[]; added: number; rejectedCount: number }>({ op: 'import', paths });
    if (kind === 'deck' && r.files[0] !== undefined) await load(Number(a), r.files[0]);
    else if (r.rejectedCount) toast('warning', tr(`${r.added} morceaux ajoutés, ${r.rejectedCount} fichiers refusés`, `${r.added} tracks added, ${r.rejectedCount} files rejected`));
    else toast('success', tr(`${r.added} morceaux ajoutés`, `${r.added} tracks added`));
  } catch (e) {
    fail(e);
  }
}

/** Écoute le glisser-déposer du système ; sans effet dans un navigateur, qui ne donne pas les chemins. */
export function listenFiles(): () => void {
  if (!native) return () => undefined;
  let off: (() => void) | null = null;
  let dead = false;
  void import('@tauri-apps/api/webview').then(({ getCurrentWebview }) => getCurrentWebview().onDragDropEvent(({ payload: p }) => {
    if (p.type === 'leave') return endFiles();
    // Position en pixels physiques : ramenée à ceux de la page.
    const k = window.devicePixelRatio || 1;
    const [x, y] = [p.position.x / k, p.position.y / k];
    if (p.type !== 'drop') return hoverFiles(x, y);
    endFiles();
    void dropFiles(p.paths, fileZone(x, y));
  })).then((f) => {
    if (dead) f();
    else off = f;
  }).catch(fail);
  return () => {
    dead = true;
    off?.();
  };
}
