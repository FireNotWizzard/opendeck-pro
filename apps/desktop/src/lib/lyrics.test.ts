import { expect, test } from 'vitest';
import { lineAt } from './lyrics';

test('la ligne chantée est la dernière commencée', () => {
  const l = [2, 5, 5, 9].map((t) => ({ t, text: '' }));
  expect([0, 2, 4.9, 5, 8, 100].map((t) => lineAt(l, t))).toEqual([-1, 0, 0, 2, 2, 3]);
  expect(lineAt([], 3)).toBe(-1);
});
