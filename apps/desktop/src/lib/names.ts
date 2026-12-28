// Noms affichés des réglages d'effets, dans les deux langues.
import { lang, tr } from './i18n';

const FR: Record<string, string> = {
  delay: 'Écho et délai', distortion: 'Distorsion', filter: 'Filtre', modulation: 'Modulation', pitch: 'Hauteur', reverb: 'Réverbération', rhythm: 'Rythme', transition: 'Transition',
  attack: 'Attaque', bias: 'Asymétrie', bits: 'Bits', center: 'Centre', color: 'Couleur', curve: 'Courbe', cutoff: 'Coupure', damping: 'Amorti', decay: 'Déclin', depth: 'Profondeur',
  downsample: 'Réduction', drive: 'Saturation', duty: 'Ouverture', fade: 'Fondu', feedback: 'Retour', freeze: 'Gel', frequency: 'Fréquence', grain: 'Grain', high: 'Aigu', length: 'Longueur', lfo: 'Oscillation',
  low: 'Grave', mid: 'Médium', octave: 'Octave', offset: 'Décalage', pattern: 'Motif', phase: 'Phase', rate: 'Vitesse', resonance: 'Résonance', shape: 'Forme', speed: 'Vitesse', spread: 'Largeur',
  sweep: 'Balayage', time: 'Durée', tone: 'Timbre', warmth: 'Chaleur', width: 'Largeur', wow: 'Pleurage',
};
export function paramName(k: string): string {
  if (lang() === 'fr' && FR[k]) return FR[k];
  return k.charAt(0).toUpperCase() + k.slice(1);
}

export const STEMS = () => [tr('Voix', 'Vocals'), tr('Batterie', 'Drums'), tr('Basse', 'Bass'), tr('Mélodie', 'Melody'), tr('Autre', 'Other')];
