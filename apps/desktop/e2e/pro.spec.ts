import { deck, expect, layout, test } from './fixtures';

test('écran « 2-Deck Pro » : chaque commande agit sur le vrai moteur', async ({ app, server }) => {
  await layout(app, '2-Deck Pro');
  const songs = await server.tracks();
  for (const d of [0, 1]) await server.call('load', { deck: d, id: songs[d]?.id });
  const one = deck(app, 1);
  await expect(one).toContainText(songs[0]?.title ?? '?');
  await expect.poll(async () => (await server.state()).app.decks.slice(0, 2).every((x) => x?.track && !x.decoding)).toBe(true);
  const d0 = () => server.deck(0);

  // Rien ne dépasse de l'écran ni ne recouvre la table de mixage, même avec un contrôleur branché et un enregistrement en cours.
  await server.call('hwPlug', { name: 'DJControl Inpulse 200 Mk2' });
  await app.locator('.live-btn').first().click();
  for (const w of [1100, 1280, 1366, 1440, 1600, 1730, 1920]) {
    await app.setViewportSize({ width: w, height: w === 1920 ? 1080 : 860 });
    const [a, m, b] = await Promise.all([one, app.getByRole('region', { name: 'Table de mixage' }), deck(app, 2)].map((l) => l.boundingBox()));
    expect(m && a && a.x + a.width <= m.x, `deck 1 à ${w}`).toBe(true);
    expect(m && b && m.x + m.width <= b.x && b.x + b.width <= w, `deck 2 à ${w}`).toBe(true);
    const over = await one.evaluate((el) => Math.max(...[...el.querySelectorAll('.pro-body > *, .pro-head > *')].map((c) => c.getBoundingClientRect().right)) - el.getBoundingClientRect().right);
    expect(over, `contenu du deck à ${w}`).toBeLessThanOrEqual(0);
    await expect(app.getByTestId('settings')).toBeInViewport({ ratio: 1 });
    // Le menu de tous les modes de pads et la rangée de repères ne sont jamais coupés.
    const cut = await one.locator('.pad-modes').evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(cut, `modes de pads à ${w}`).toBeLessThanOrEqual(0);
    await expect(one.locator('.pad-modes [aria-haspopup=menu]')).toBeVisible();
  }
  await app.locator('.live-btn').first().click();
  await server.call('hwPlug', { name: null });

  await one.getByRole('button', { name: 'Lecture' }).click();
  await expect.poll(async () => (await d0()).playing).toBe(true);
  await expect(app.getByTestId('pro-place-0')).toHaveText(/^\d+\.\d+\.[1-4]$/);
  await one.getByRole('button', { name: 'SLIP' }).click();
  await expect.poll(async () => (await d0()).slip).toBe(true);
  await one.getByRole('button', { name: 'Doubler' }).click();
  await one.getByRole('button', { name: 'Boucle', exact: true }).click();
  await expect.poll(async () => (await d0()).loopActive).toBe(true);
  const l = await d0();
  expect((((l.loopOut ?? 0) - (l.loopIn ?? 0)) * (songs[0]?.bpm ?? 0)) / 60).toBeCloseTo(8, 1);
  await one.getByRole('button', { name: 'Boucle', exact: true }).click();
  await one.getByRole('button', { name: 'Diviser' }).click();

  // Repère en boucle, puis backspin : les pads de la platine agissent sur le vrai deck.
  await server.call('engine', { cmds: [{ target: 'deck', deck: 0, cmd: { t: 'hotcueAssign', index: 0, sec: 8 } }] });
  const pads = async (name: string) => {
    await one.locator('.pad-modes [aria-haspopup=menu]').click();
    await app.getByRole('menuitem', { name }).click();
  };
  await pads('Repères en boucle');
  await one.locator('.pad').first().click();
  await expect.poll(async () => (await d0()).loopIn).toBeCloseTo(8, 2);
  await one.locator('.pad').first().click();
  await expect.poll(async () => (await d0()).loopActive).toBe(false);
  await one.getByRole('button', { name: 'SLIP' }).click();
  await pads('Frein et backspin');
  await one.getByRole('button', { name: /Backspin/ }).first().click();
  await expect.poll(async () => (await d0()).playing).toBe(false);
  await one.getByRole('button', { name: 'Lecture' }).click();

  // Tonalité : un demi-ton par bouton, douze au menu.
  await one.getByRole('button', { name: 'Un demi-ton plus haut' }).click();
  await expect.poll(async () => (await d0()).keyShift).toBe(1);
  await app.getByTestId('key-0').click();
  await app.getByRole('menuitem', { name: 'Plus bas' }).hover();
  await app.getByRole('menuitem', { name: /^-12/ }).click();
  await expect.poll(async () => (await d0()).keyShift).toBe(-12);

  // Plateau : le tourner scratche.
  const jog = one.getByRole('img', { name: /Plateau/ });
  const box = await jog.boundingBox();
  if (!box) throw new Error('plateau invisible');
  await app.mouse.move(box.x + box.width * 0.85, box.y + box.height / 2);
  await app.mouse.down();
  await expect.poll(async () => (await d0()).scratching).toBe(true);
  await app.mouse.move(box.x + box.width / 2, box.y + box.height * 0.85, { steps: 5 });
  await app.mouse.up();
  await expect.poll(async () => (await d0()).scratching).toBe(false);

  // Égaliseur à deux bandes : le médium repasse au neutre au lieu de rester coupé en cachette.
  await server.call('engine', { cmds: [{ target: 'deck', deck: 0, cmd: { t: 'eqKill', band: 1, on: true } }] });
  await app.getByRole('button', { name: 'Mode de l’égaliseur' }).click();
  await app.getByRole('menuitem', { name: '2 bandes + filtre' }).click();
  await expect.poll(async () => (await d0()).eqKill).toBe(0);
  await expect(app.getByRole('group', { name: 'Voie 1' }).getByRole('button', { name: 'Médium' })).toHaveCount(0);
  await app.getByRole('button', { name: 'Mode de l’égaliseur' }).click();
  await app.getByRole('menuitem', { name: '3 bandes' }).click();

  // Barre du haut : effets au-dessus de la bibliothèque, micro.
  await app.getByRole('button', { name: 'FX', exact: true }).click();
  await expect(app.getByRole('tab', { name: 'Effets' })).toHaveAttribute('aria-selected', 'true');
  await expect(app.getByTestId('track-count')).toBeVisible();
  await app.getByRole('button', { name: 'Fermer le panneau' }).click();
  await app.getByRole('button', { name: 'Ouvrir le micro' }).click();
  await expect.poll(async () => (await server.state()).engine.micOn).toBe(true);
  await app.getByRole('button', { name: 'Fermer le micro' }).click();
  await server.call('engine', { cmds: [{ target: 'deck', deck: 0, cmd: { t: 'setKeyShift', semitones: 0 } }, { target: 'deck', deck: 0, cmd: { t: 'setSlip', on: false } }] });
});
