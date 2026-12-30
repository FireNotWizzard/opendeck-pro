import { deck, drag, expect, row, test } from './fixtures';

test('Jeu : tout part à l’appui, le Quantize général est coupé d’origine et se choisit en haut', async ({ app, server }) => {
  await drag(app, row(app, 'Marée basse'), deck(app, 1));
  await expect(deck(app, 1)).toContainText('Nora Vell');
  const press = async (name: string) => {
    await deck(app, 1).getByRole('button', { name, exact: true }).hover();
    await app.mouse.down();
  };
  // Bouton encore enfoncé : l'action est déjà faite, une seule fois.
  await press('Lecture');
  await expect.poll(async () => (await server.deck(0)).playing).toBe(true);
  await app.mouse.up();
  await app.waitForTimeout(150);
  expect((await server.deck(0)).playing).toBe(true);
  await press('Boucle');
  await expect.poll(async () => (await server.deck(0)).loopActive).toBe(true);
  await app.mouse.up();
  await deck(app, 1).getByRole('button', { name: 'Boucle', exact: true }).focus();
  await app.keyboard.press('Enter');
  await expect.poll(async () => (await server.deck(0)).loopActive).toBe(false);

  const q = app.getByTestId('quantize');
  await expect(q).toContainText('OFF');
  expect((await server.deck(0)).quantize).toBe(false);
  await q.click();
  await app.getByRole('menuitemcheckbox', { name: '1/4 temps' }).or(app.getByRole('menuitem', { name: '1/4 temps' })).first().click();
  await expect(q).toContainText('1/4');
  await expect.poll(async () => (await server.state()).engine.decks.every((d) => d.quantize)).toBe(true);
  await expect(app.getByTestId('pad-latency')).toContainText(/\d ms/);
  await server.call('settings', { patch: { decks: { gridStep: 0 } } });
  await expect(q).toContainText('OFF');
});
