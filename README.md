# Koro Zephyr

Lanceur personnel pour la build larp d'Enzo (larp + ordonnanceur de VODKA 0.7.5).
Tauri 2 ; l'apparence et les icônes reprennent le lanceur de VODKA (vodka-rdna), GPL-3.0.

- `pnpm dev` : l'interface dans un navigateur, avec un faux moteur (`src/mock.ts`) et des fichiers d'exemple dans `fixtures/` (non versionnés).
- `pnpm tauri build --no-bundle` : `src-tauri/target/release/koro-zephyr.exe` (fait par la CI, branche `zephyr-build`).
