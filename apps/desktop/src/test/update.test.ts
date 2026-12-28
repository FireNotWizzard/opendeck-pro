import { beforeEach, describe, expect, it, vi } from 'vitest';
import { setLang } from '../lib/i18n';
import { useOverlay } from '../lib/overlay';
import { loadPrefs, prefs } from '../lib/prefs';
import { allowUpdates, checkUpdate, hideUpdate, installUpdate, parseNotes, startUpdates, useUpdate } from '../lib/update';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke,
  Channel: class {
    onmessage: (v: unknown) => void = () => undefined;
  },
}));
vi.mock('../lib/transport', () => ({ native: true, call: vi.fn(() => Promise.resolve(null)), blob: vi.fn(), subscribe: vi.fn() }));
vi.stubGlobal('window', globalThis);

const release = { version: '0.2.0', notes: '' };
const step = () => useUpdate.getState().step;
const messages = () => useOverlay.getState().toasts.map((t) => t.text);
beforeEach(() => {
  setLang('fr');
  invoke.mockReset();
  useUpdate.setState({ step: 'idle', release: null, progress: 0, hidden: false });
  useOverlay.setState({ toasts: [] });
});

describe('mise à jour', () => {
  it('ne contacte personne sans accord, puis une seule fois par démarrage', async () => {
    loadPrefs(null);
    startUpdates();
    allowUpdates(false);
    expect(invoke).not.toHaveBeenCalled();
    expect(prefs().updates).toBe('off');
    invoke.mockResolvedValue(release);
    allowUpdates(true);
    startUpdates();
    await vi.waitFor(() => expect(step()).toBe('offer'));
    expect(invoke.mock.calls).toEqual([['update_check']]);
  });

  it('reste discrète au démarrage, répond toujours à une demande', async () => {
    invoke.mockRejectedValue(new Error('GitHub ne répond pas'));
    await checkUpdate(false);
    expect(messages()).toEqual([]);
    await checkUpdate(true);
    expect(messages()).toEqual(['GitHub ne répond pas']);
    invoke.mockResolvedValue(null);
    await checkUpdate(true);
    expect(messages()).toContain('Vous avez la dernière version');
    expect(step()).toBe('idle');
  });

  it('rouvre un message remis à plus tard, sans chercher de nouveau', async () => {
    invoke.mockResolvedValue(release);
    await checkUpdate(false);
    hideUpdate();
    await checkUpdate(true);
    expect(useUpdate.getState().hidden).toBe(false);
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it('suit le téléchargement et attend la fin de la musique', async () => {
    useUpdate.setState({ step: 'offer', release });
    let end: (v: boolean) => void = () => undefined;
    invoke.mockImplementation((_: string, a: { progress: { onmessage: (p: number) => void } }) => {
      a.progress.onmessage(0.42);
      return new Promise<boolean>((ok) => (end = ok));
    });
    const first = installUpdate();
    await vi.waitFor(() => expect(useUpdate.getState().progress).toBe(0.42));
    expect(step()).toBe('download');
    // Un deuxième clic pendant le téléchargement ne lance rien.
    await installUpdate();
    expect(invoke).toHaveBeenCalledTimes(1);
    end(false);
    await first;
    expect(step()).toBe('ready');
  });

  it('propose de réessayer après un échec', async () => {
    useUpdate.setState({ step: 'offer', release, hidden: true });
    invoke.mockRejectedValue('Le fichier reçu n’est pas signé');
    await installUpdate();
    expect(useUpdate.getState()).toMatchObject({ step: 'offer', hidden: false });
    expect(messages()).toEqual(['Le fichier reçu n’est pas signé']);
  });

  it('lit les nouveautés sans interpréter le HTML', () => {
    expect(parseNotes('Résumé.\n\n### Mixer\n- Un effet\n  de plus.\n- <b>Deux</b>\n\n### Fin\n- Trois\n')).toEqual([
      { title: '', items: ['Résumé.'] },
      { title: 'Mixer', items: ['Un effet de plus.', '<b>Deux</b>'] },
      { title: 'Fin', items: ['Trois'] },
    ]);
    expect(parseNotes('- **Sync** en un clic (`S`)')).toEqual([{ title: '', items: ['Sync en un clic (S)'] }]);
    expect(parseNotes('')).toEqual([]);
  });
});
