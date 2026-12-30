import { expect, test as base } from '@playwright/test';
import { Server } from './fixtures';

const test = base.extend<{ slow: Server }>({
  slow: async ({}, use) => {
    const s = new Server();
    await s.start('--stalled-audio', '9');
    await use(s);
    await s.stop();
  },
});

test('Démarrage : étapes réelles, entrée sans attendre une carte son lente, puis le son arrive', async ({ page, slow }) => {
  await page.goto(slow.url);
  const splash = page.locator('#splash');
  const step = (id: string) => splash.locator(`li[data-step="${id}"]`);
  await expect(step('library')).toHaveAttribute('data-state', 'done');
  await expect(step('samples')).toHaveAttribute('data-state', 'done');
  await expect(step('audio')).toHaveAttribute('data-state', 'run');
  await expect(splash.locator('li')).toHaveCount(6);
  const go = splash.getByRole('button', { name: 'Démarrer sans attendre' });
  await expect(go).toBeHidden();
  await expect(go).toBeVisible({ timeout: 7_000 });
  await page.screenshot({ path: 'test-results/demarrage.png' });
  await go.click();
  await expect(splash).toHaveCount(0);
  await expect(page.locator('.hud')).toContainText('Pas de son');
  await expect(page.locator('.hud')).toContainText('ms', { timeout: 8_000 });
});

test('Démarrage : l’écran s’efface seul quand tout est prêt', async ({ page, browser }) => {
  const s = new Server();
  await s.start();
  await page.goto(s.url);
  await expect(page.locator('#splash')).toHaveCount(0, { timeout: 4_000 });
  await expect(page.getByTestId('quantize')).toContainText('OFF');
  // Premier lancement sur un système en anglais.
  const en = await browser.newPage({ locale: 'en-US' });
  await en.goto(s.url);
  await expect(en.getByRole('navigation', { name: 'Views' })).toBeVisible();
  await s.stop();
});
