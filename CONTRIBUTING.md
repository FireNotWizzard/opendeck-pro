# Contribuer à OpenDeck Pro

Application DJ de bureau, 100 % locale et open-source (MIT). Rust + Tauri v2 + React/TypeScript.
Documentation et interface en **français** (l'interface existe aussi en anglais).

## Règles non négociables
- **Aucun faux code** : pas de `TODO`, de bouchon silencieux ni de bouton décoratif dans ce qui est livré.
- **Thread audio** (`Engine::process` et tout ce qu'il appelle) : aucune allocation, aucun verrou, aucune E/S,
  aucun appel système bloquant. Le test `crates/audio-engine/tests/realtime.rs` compte les `malloc/free`, C++ compris.
- **SQL toujours paramétré**, chemins de fichiers toujours validés (`opendeck_library::paths`), sous-processus
  lancés avec des arguments typés, un délai maximal et jamais via un shell.
- **Zéro télémétrie**. Aucun appel réseau sans action explicite de l'utilisateur. La recherche de mise à jour ne part
  qu'après son accord, demandé une fois.
- Secrets (Icecast, WebDAV, S3) dans le trousseau du système uniquement, jamais dans les journaux ni en base.
- Pas de binaire audio, de modèle ONNX ni de secret dans Git. La clé de signature reste hors du dossier du projet :
  ne jamais la lire, l'afficher ni la journaliser, passer par `scripts/import-signing-key`.
- Dire honnêtement ce qui n'a pas été testé sur du vrai matériel (`docs/VALIDATION_REPORT.md`).

## Commandes
```bash
./scripts/setup.sh          # dépendances système + pnpm + hooks
./scripts/dev.sh            # application Tauri en développement
./scripts/dev.sh web        # même application dans un navigateur, moteur réel, sortie virtuelle
just check                  # fmt + clippy + tsc + eslint
just test                   # tests Rust + Vitest
just e2e                    # Playwright contre le vrai moteur
just verify                 # tout ce que fait l'intégration continue, sur place ; --rapide avant un commit
./scripts/build-release.sh  # paquets de la plateforme courante
```
Lancer un seul test : `cargo test -p opendeck-engine --test engine -- smart_sync`.

## Conventions
- Commits conventionnels : `feat:`, `fix:`, `perf:`, `sec:`, `test:`, `docs:`, `ci:`.
- `rustfmt.toml` (120 colonnes), `clippy -D warnings`, commentaires en français, brefs, qui disent *pourquoi*.
- Commandes moteur : énumérations serde `Copy` de `crates/audio-engine/src/commands.rs`. Tout ajout doit être
  reflété dans `apps/desktop/src/lib/types.ts` et couvert par un test.
- Mettre à jour `PROGRESS.md` à chaque jalon.
- Le sujet d'un commit `feat:`, `fix:`, `perf:` ou `sec:` devient une ligne des nouveautés affichées dans l'application :
  l'écrire pour un DJ, pas pour un développeur.
- Tout changement de l'application fusionné dans `main` publie une version. Ne fusionner que ce qui est prêt.
