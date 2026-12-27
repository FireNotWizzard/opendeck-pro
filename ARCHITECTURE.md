# Architecture

```
apps/desktop            React + TypeScript (Vite), rendu WebGL2 des formes d'onde
  └─ src-tauri          Coque Tauri v2 : fenêtres, permissions minimales, pont IPC
crates/
  stretch               Signalsmith Stretch (C++ vendorisé) derrière une interface sûre
  audio-engine          Moteur temps réel : decks, mixage, effets, sampler, DVS, enregistrement, cartes son
  analyzer              BPM, grille, tonalité, énergie, phrases, formes d'onde, empreintes
  stems                 Séparation de sources : ONNX Runtime ou repli DSP, cache disque
  hardware              Hercules Mk2, MIDI/HID, MIDI Learn, scripts Rhai isolés, simulateur
  library               SQLite, imports/exports, crates intelligentes, rangement réversible
  app-core              Orchestration et protocole de commandes unique, utilisé par Tauri, la CLI et les tests
  cli                   `opendeck-cli` : traitements par lots et serveur local de développement
```

## Flux temps réel
```
Interface / contrôleur ──commandes──► file sans verrou ──► Engine::process (thread audio) ──► carte son
        ▲                                                        │
        └────────────── instantané d'atomiques (60 Hz) ◄─────────┤
        thread de nettoyage ◄── morceaux déchargés, listes ◄─────┘  (rien n'est libéré côté audio)
```
- Les morceaux sont décodés par blocs de 8 192 trames publiés un à un : la lecture démarre avant la fin du décodage.
- Le time-stretch tourne en parallèle de la voie directe avec compensation de latence, pour que le keylock reste
  calé sur le temps. Les repositionnements (≈ 0,9 ms) sont limités à un par rappel.
- Boucle, slip, Flip, slicer et censor travaillent sur la position source, donc à l'échantillon près.
- Chaîne de sortie : decks → effets → faders → crossfader → micro/talkover → effets master → limiteur → prises
  (enregistrement, diffusion) → routage Master / Booth / Casque / sorties directes.

## Changement de carte son
Le moteur est déplacé dans le rappel audio puis rendu à la fermeture du flux. Une carte débranchée fait basculer sur
une sortie virtuelle : la lecture continue, et la carte est rouverte dès son retour.
