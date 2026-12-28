import { useId } from 'react';
import { usePrefs } from '../lib/prefs';

/*
 * Logo fourni par l'auteur, recopié de `assets/brand/opendeck-logo-{dark,light}.svg` : seules deux couleurs changent
 * entre les deux versions, choisies ici selon le mode jour. En ligne plutôt qu'en image pour être cadré au plus près.
 */
const HEADSET = [
  'M 43 218 L 43 207 C 43 108 111 52 200 52 C 289 52 357 108 357 207 L 357 218 L 343 218 L 343 207 C 343 118 282 65 200 65 C 118 65 57 118 57 207 L 57 218 Z',
  'M 111 114 C 134 90 165 78 200 78 C 235 78 266 90 289 114 C 293 118 291 124 285 123 C 279 122 275 118 271 114 C 252 98 227 90 200 90 C 173 90 148 98 129 114 C 125 118 121 122 115 123 C 109 124 107 118 111 114 Z',
  'M 55 188 C 46 188 37 197 37 210 L 37 238 C 37 251 46 260 55 260 Z',
  'M 345 188 C 354 188 363 197 363 210 L 363 238 C 363 251 354 260 345 260 Z',
];
const RAYS = ['200,224 84.27,231.89 84.27,216.11', '200,224 112.59,147.74 123.74,136.59', '200,224 192.11,108.27 207.89,108.27', '200,224 276.26,136.59 287.41,147.74', '200,224 315.73,216.11 315.73,231.89'];
const LETTERS: [string, string][] = [
  ['M 25 18 C 39 17 50 26 50 41 C 50 56 39 66 24 66 C 9 66 0 56 0 42 C 0 27 10 19 25 18 Z M 25 35 C 31 35 34 38 34 42 C 34 46 30 49 24 49 C 19 49 16 46 16 42 C 16 38 19 35 25 35 Z', 'translate(0.0, 0.0) rotate(-1.0 25.0 42.0)'],
  ['M 10 18 C 18 17 24 19 29 19 C 45 18 56 26 56 41 C 56 56 44 64 29 63 C 24 63 22 65 21 71 L 20 82 C 19 87 14 89 9 88 C 3 87 1 82 1 75 L 2 32 C 2 24 4 19 10 18 Z M 29 35 C 36 35 41 37 41 41 C 41 45 36 47 29 47 C 22 47 18 45 18 41 C 18 37 22 35 29 35 Z', 'translate(58.0, 1.5) rotate(0.8 28.0 42.0)'],
  ['M 24 17 C 39 17 48 26 48 39 C 48 43 46 44 41 44 L 18 44 C 17 47 18 52 25 52 C 31 52 36 50 42 50 C 46 50 47 54 45 58 C 41 64 33 67 24 67 C 9 67 0 56 0 42 C 0 27 10 17 24 17 Z M 24 28.5 C 29 28.5 32 30.5 32 33.5 C 32 35.5 30 36 24 36 C 19 36 16 35 16 33.5 C 16 30.5 19 28.5 24 28.5 Z', 'translate(121.0, -1.0) rotate(-1.1 24.0 42.0)'],
  ['M 9 19 C 14 18 17 20 19 23 C 22 19 27 18 33 18 C 42 18 48 25 48 37 L 49 59 C 49 64 45 66 39 66 C 34 66 31 63 31 58 L 31 41 C 31 36 28 33 24 33 C 20 33 18 36 18 41 L 18 59 C 18 64 14 66 9 66 C 4 66 1 63 1 58 L 1 28 C 1 22 4 19 9 19 Z', 'translate(176.0, 1.0) rotate(0.9 24.5 42.0)'],
  ['M 40 0 C 46 0 50 4 50 11 L 49 58 C 49 63 45 66 39 66 C 34 66 31 64 30 61 C 27 65 22 66 18 66 C 7 66 0 56 0 42 C 0 27 9 18 21 18 C 26 18 30 20 33 23 L 33 10 C 33 4 36 0 40 0 Z M 25 36 C 30 36 33 38 33 42 C 33 46 30 49 24 49 C 19 49 16 46 16 42 C 16 38 19 36 25 36 Z', 'translate(232.0, -1.5) rotate(-0.8 25.0 42.0)'],
  ['M 24 17 C 39 17 48 26 48 39 C 48 43 46 44 41 44 L 18 44 C 17 47 18 52 25 52 C 31 52 36 50 42 50 C 46 50 47 54 45 58 C 41 64 33 67 24 67 C 9 67 0 56 0 42 C 0 27 10 17 24 17 Z M 24 28.5 C 29 28.5 32 30.5 32 33.5 C 32 35.5 30 36 24 36 C 19 36 16 35 16 33.5 C 16 30.5 19 28.5 24 28.5 Z', 'translate(290.0, 1.0) rotate(0.6 24.0 42.0)'],
  ['M 25 18 C 36 18 44 23 44 30 C 44 34 40 36 35 36 C 30 36 28 32 24 32 C 19 32 16 36 16 42 C 16 48 19 52 25 52 C 30 52 32 48 37 48 C 41 48 44 51 44 55 C 43 62 35 66 24 66 C 9 66 0 56 0 42 C 0 27 10 18 25 18 Z', 'translate(345.0, -0.5) rotate(1.1 22.0 42.0)'],
  ['M 9 0 C 14 0 18 4 18 10 L 18 35 L 30 22 C 34 18 40 17 44 20 C 47 23 47 28 43 32 L 32 42 L 45 55 C 48 59 47 64 42 66 C 37 68 32 65 29 61 L 19 48 L 18 59 C 18 64 14 66 9 66 C 4 66 1 63 1 58 L 1 10 C 1 4 4 0 9 0 Z', 'translate(396.0, 1.0) rotate(-0.9 23.5 42.0)'],
];

function Mark() {
  const id = useId();
  const day = usePrefs((s) => s.day);
  const ink = day ? '#111827' : '#ffffff';
  return (
    <>
      <defs>
        <mask id={`${id}m`} maskUnits="userSpaceOnUse" x="0" y="0" width="400" height="400"><rect width="400" height="400" fill="#fff" /><circle cx="200" cy="224" r="4.6" fill="#000" /></mask>
        <clipPath id={`${id}c`}><circle cx="200" cy="224" r="100" /></clipPath>
      </defs>
      <g fill={ink}>
        {HEADSET.map((d) => <path key={d} d={d} />)}
        <rect x="61" y="174" width="19" height="100" rx="9.5" />
        <rect x="320" y="174" width="19" height="100" rx="9.5" />
      </g>
      <g mask={`url(#${id}m)`}>
        <circle cx="200" cy="224" r="110" fill={ink} />
        <g clipPath={`url(#${id}c)`}>
          <circle cx="200" cy="224" r="100" fill="#005bb8" />
          {[44, 54, 64, 74, 84, 93].map((r) => <circle key={r} cx="200" cy="224" r={r} fill="none" stroke="#00438a" strokeWidth="1.15" opacity="0.72" />)}
          {RAYS.map((p) => <polygon key={p} points={p} fill="#ffd000" />)}
          <polygon points="200,224 84,340 316,340" fill="#de162c" />
          <circle cx="200" cy="224" r="30.5" fill="none" stroke={day ? '#ffffff' : '#f1f5f9'} strokeWidth="4" opacity={day ? 0.96 : 0.95} />
          <circle cx="200" cy="224" r="10.5" fill={ink} />
        </g>
      </g>
    </>
  );
}

/** Le pictogramme seul. */
export const LogoMark = ({ size = 24 }: { size?: number }) => (
  <svg className="logo-mark" viewBox="33 44 334 298" height={size} width={(size * 334) / 298} role="img" aria-label="OpenDeck Pro"><Mark /></svg>
);

/** Le pictogramme et le nom. */
export function Logo({ height = 26 }: { height?: number }) {
  const ink = usePrefs((s) => s.day) ? '#111827' : '#ffffff';
  return (
    <svg className="logo" viewBox="40 44 694 184" height={height} width={(height * 694) / 184} role="img" aria-label="OpenDeck Pro">
      <g transform="translate(18, 16) scale(0.62)"><Mark /></g>
      <g transform="translate(264, 110.53) scale(1.0564)" fill={ink} fillRule="evenodd">
        {LETTERS.map(([d, transform]) => <path key={transform} d={d} transform={transform} />)}
      </g>
    </svg>
  );
}
