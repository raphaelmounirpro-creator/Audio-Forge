# Distribution d’AudioForge

La candidature SignPath Foundation a été envoyée et sa réception confirmée. AudioForge n’est pas encore admis ou signé. Aucune attribution de signature effective n’est affichée.

## Téléchargement

Les versions publiques seront disponibles sur [GitHub Releases](https://github.com/raphaelmounirpro-creator/Audio-Forge/releases). Les installateurs de test non signés restent dans les dossiers locaux sous `releases/` pendant la revue de distribution. Le [ZIP de la branche principale](https://github.com/raphaelmounirpro-creator/Audio-Forge/archive/refs/heads/main.zip) contient les sources pour compiler AudioForge.

AudioForge propose une interface française Windows pour analyser des liens de médias autorisés, télécharger de l’audio ou de la vidéo, gérer une file d’attente et un historique local, et convertir l’audio avec FFmpeg. Il reste une version de développement ; les parcours réseau complets nécessitent encore des essais.

## Licences et sources

AudioForge récupère yt-dlp, FFmpeg et Deno depuis leurs distributeurs officiels, à la première analyse de liens ou lors d’une préparation manuelle. L’application vérifie leurs SHA-256 avant de reprendre l’analyse. `npm run release:check` vérifie que l’installateur distribue uniquement AudioForge et ses ressources autorisées. Les demandes préparées dans [SOURCE-REQUESTS.md](SOURCE-REQUESTS.md) concernent la redistribution directe des programmes tiers.

Les licences des bibliothèques compilées dans AudioForge sont générées par `npm run notices:deps` dans `src-tauri/notices/`, puis installées avec l'application. Les textes absents des paquets amont sont verrouillés par URL immuable et SHA-256. Voir [THIRD_PARTY_LICENSES.md](../../THIRD_PARTY_LICENSES.md).

Les points restants sont dans [STATUS.json](STATUS.json).

## Avant publication

Voir [l’audit du parcours depuis GitHub jusqu’au premier téléchargement](AUDIT-INSTALLATION.md).

1. Résoudre les points de STATUS.json : conditions du runtime C MSVC lié statiquement et revue humaine des notices générées.
2. Vérifier que le paquet destiné à la release correspond à l’empreinte du paquet installé et testé dans Sandbox. Le [rapport de validation](VALIDATION.md#validation-du-paquet-actuel--18-novembre-2026) consigne le téléchargement des composants et la conversion réussis dans l’application.
3. Exécuter `npm run release:check`.
4. Pour chaque nouvelle version signée, définir le même numéro dans `package.json` et `src-tauri/tauri.conf.json`, puis lancer le workflow **Windows - validation et signature SignPath** sur `main` avec l’option `sign`. Utiliser un numéro sans tag ni brouillon existant. Après les validations et la signature, le workflow prépare un brouillon GitHub Releases lié au commit construit, avec `AudioForge_<version>_x64-setup.exe` et `SHA256SUMS.txt`.
5. Pour activer la mise à jour dans AudioForge, exécuter `node scripts/prepare-app-update.mjs <chemin-vers-installateur-signé>` avec le trousseau Tauri enregistré et joindre le fichier `latest.json` au brouillon. Vérifier l’installateur et les notes de version avant de publier le brouillon comme dernière version stable. Télécharger ensuite les fichiers publics et comparer leurs empreintes.

La publication de sources seules ne satisfait pas à elle seule l’exigence SignPath d’un logiciel déjà diffusé sous la forme à signer. Une version non signée peut être publiée une fois les points de STATUS.json résolus.
