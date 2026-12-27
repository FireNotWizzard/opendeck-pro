# Journal d'avancement

## Phase 0 : socle (terminée)
- Monorepo Cargo + pnpm, licence MIT, règles de style, `.gitignore` strict.

## Phase 1 : moteur audio (terminée)
- 4 decks, tempo ±100 %, keylock Signalsmith Stretch, ±12 demi-tons, synchro simple et intelligente, quantification,
  boucles, roll, slicer, censor, slip, Flip, stems, FX (33 algorithmes, 66 presets), sampler 16 × 4, séquenceur
  8 pistes, micro, talkover, limiteur, LUFS, DVS, enregistrement découpé, timeline hors ligne, cartes son.
- Preuves : 68 tests. 0 allocation Rust ou C++ dans le rappel audio, 4 decks étirés + 12 effets ≈ 10 % de charge
  moyenne d'un cœur du conteneur de développement.

### Problèmes trouvés par les tests et corrigés
- Le point CUE glissait de 5 ms à chaque relâchement : le fondu d'arrêt continuait de lire après le saut.
- Un repositionnement du time-stretch coûte ≈ 0,9 ms : quatre decks sautant ensemble pouvaient dépasser le tampon.
  Ils sont désormais étalés, un par rappel.
- Nombres dénormalisés dans les queues de réverbération : mode FTZ/DAZ activé pendant le rappel.
