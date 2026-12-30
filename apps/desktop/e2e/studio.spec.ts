import { mkdirSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import type { Project } from '../src/lib/types';
import { answer, deck, dock, expect, layout, row, test } from './fixtures';

test('timeline : monter, retoucher, annuler, lire et exporter', async ({ app, server }) => {
  await layout(app, 'Timeline');
  // Le montage est enregistré tout seul : on lit ce qui est vraiment gardé.
  const count = async () => (await server.call<{ data: Project }[]>('docList', { kind: 'timeline' }))[0]?.data.clips.length;
  await row(app, 'Marée basse').click();
  await row(app, 'Néon sur le quai').click({ modifiers: ['Control'] });
  await row(app, 'Ligne 13').click({ modifiers: ['Control'] });
  await app.getByRole('button', { name: 'Monter la sélection (3)' }).click();
  await expect.poll(count).toBe(3);
  await app.getByTestId('timeline').click({ position: { x: 60, y: 70 } });
  await app.getByRole('button', { name: 'Supprimer (Suppr)' }).or(app.locator('button[title="Supprimer (Suppr)"]')).first().click();
  await expect.poll(count).toBe(2);
  await app.getByRole('button', { name: 'Annuler', exact: true }).click();
  await expect.poll(count).toBe(3);

  await app.getByTestId('tl-play').click();
  await expect.poll(async () => (await server.state()).engine.previewSec ?? 0).toBeGreaterThan(0.5);
  await app.getByTestId('tl-play').click();
  await expect.poll(async () => (await server.state()).app.timeline.playing).toBe(false);

  const out = join(server.dir, 'exports');
  mkdirSync(out);
  await app.getByRole('button', { name: 'Exporter', exact: true }).click();
  await app.getByRole('menuitem', { name: /WAV/ }).first().click();
  await answer(app, out);
  await expect(app.locator('.toast').filter({ hasText: 'exporté' })).toBeVisible({ timeout: 45_000 });
  const files = readdirSync(out);
  const wav = files.find((f) => f.endsWith('.wav')) ?? '';
  expect(statSync(join(out, wav)).size).toBeGreaterThan(5_000_000);
  expect(files.some((f) => f.endsWith('.cue'))).toBe(true);
});

test('stems : modèle absent annoncé, puis couper, comparer et échanger', async ({ app, server }) => {
  await row(app, 'Dernier métro').click();
  await app.keyboard.press('Enter');
  await expect(deck(app, 1)).toContainText('Dernier métro');
  // Sans modèle, rien n'est séparé et rien ne fait semblant.
  await expect(server.call('stemsStart', { deck: 0 })).rejects.toThrow('Aucun modèle IA');
  await expect(deck(app, 1).getByRole('button', { name: 'Aucun modèle IA — Télécharger' })).toBeVisible();
  expect((await server.deck(0)).stemsLoaded).toBe(false);

  await server.call('settings', { patch: { stems: { model: 'dsp' } } });
  await deck(app, 1).getByRole('button', { name: /Séparer voix et instruments/ }).click();
  const strip = deck(app, 1).getByRole('group', { name: 'Stems' });
  await strip.getByRole('button', { name: 'Batterie' }).click({ timeout: 40_000 });
  await expect.poll(async () => (await server.deck(0)).stemMutes & 2).toBe(2);

  await layout(app, 'Stems');
  await expect(app.getByTestId('stem-engine-0')).toContainText('Filtres, sans IA');
  const ab = app.getByRole('group', { name: 'Écoute comparée' }).first();
  await ab.getByRole('button', { name: /Original/ }).click();
  await expect.poll(async () => (await server.deck(0)).stemListen).toBe(1);
  await ab.getByRole('button', { name: /Somme/ }).click();
  await expect.poll(async () => (await server.deck(0)).stemListen).toBe(2);

  const id = (await server.tracks()).find((t) => t.title === 'Verre pilé')?.id;
  await server.call('load', { deck: 1, id });
  await server.call('stemsStart', { deck: 1 });
  const swap = app.getByRole('group', { name: 'StemSwap' });
  await swap.getByRole('radiogroup', { name: 'Voix' }).getByRole('radio', { name: '2', exact: true }).click({ timeout: 40_000 });
  await expect.poll(async () => [(await server.deck(0)).stemMutes & 1, (await server.deck(1)).stemMutes & 1]).toEqual([1, 0]);
});

test('sampler, motifs et automix', async ({ app, server }) => {
  await dock(app, 'Motifs');
  const step = app.getByRole('gridcell').first();
  // Le motif de départ a déjà des coups : on vérifie la bascule, pas une valeur.
  const [was, other] = (await step.getAttribute('aria-pressed')) === 'true' ? ['true', 'false'] : ['false', 'true'];
  await step.click();
  await expect(step).toHaveAttribute('aria-pressed', other);
  await step.click();
  await expect(step).toHaveAttribute('aria-pressed', was);

  await dock(app, 'Bibliothèque');
  await row(app, 'Verre pilé').click();
  await app.keyboard.press('Enter');
  await expect(deck(app, 1)).toContainText('Verre pilé');
  await deck(app, 1).getByRole('button', { name: 'Lecture' }).click();
  await deck(app, 1).getByRole('button', { name: 'Boucle', exact: true }).click();
  await expect.poll(async () => (await server.deck(0)).loopActive).toBe(true);
  await server.call('samplerCapture', { deck: 0, bank: 0, slot: 0 });
  await dock(app, 'Sampler');
  await expect(app.getByRole('button', { name: /^Sample 1 \S/ })).toBeVisible();

  const ids = (await server.tracks()).slice(0, 3).map((t) => t.id);
  await server.call('automixAdd', { ids, at: null });
  await dock(app, 'Assistant');
  await expect(app.locator('.queue-row')).toHaveCount(3);
  await server.call('automixClear');
});

test('enregistrer un set', async ({ app, server }) => {
  const dir = join(server.dir, 'sets');
  mkdirSync(dir, { recursive: true });
  await server.call('settings', { patch: { record: { dir, format: 'flac' } } });
  await row(app, 'Orage sec').click();
  await app.keyboard.press('Enter');
  await deck(app, 1).getByRole('button', { name: 'Lecture' }).click();
  await app.getByTestId('record').click();
  await expect.poll(async () => (await server.state()).app.recording?.seconds ?? 0, { timeout: 15_000 }).toBeGreaterThan(2);
  await app.getByTestId('record').click();
  await expect.poll(async () => (await server.state()).app.recording).toBeNull();
  await expect(app.locator('.toast').first()).toBeVisible();
});
