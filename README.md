# AudioForge

[**Télécharger le code source (ZIP)**](https://github.com/raphaelmounirpro-creator/Audio-Forge/archive/refs/heads/feat/sans-binaires-externes.zip)

**Installateur Windows x64 en préparation.** Le ZIP contient les sources pour compiler AudioForge. Voir [l’état de l’installateur Windows](docs/distribution/README.md).

Application Windows 10/11 x64 en français pour télécharger des contenus autorisés et convertir leurs pistes audio. Fonctionnement local, sans compte, abonnement, publicité, télémétrie ni API payante.

**Version de développement 0.1.0.** Les essais du moteur avec Archive.org et YouTube ainsi que la préparation des composants sur un profil vierge ont réussi. L’installateur x64 est construit localement et Windows Sandbox a bloqué le lancement du paquet non signé. La disponibilité publique est suivie dans [l’audit d’installation](docs/distribution/AUDIT-INSTALLATION.md).

## Voir l'interface

Depuis PowerShell dans le dossier du projet :

```powershell
npm ci
npm run dev
```

Ouvrir <http://127.0.0.1:1420>. L'aperçu navigateur permet de parcourir l'interface ; ses commandes natives affichent une explication, sans simuler des téléchargements réussis. Il n'envoie aucun lien à un serveur AudioForge.

## Téléchargement local et playlists

Dans **Accueil**, ajoutez un lien public ou importez une liste, puis lancez l’analyse. Cochez les titres à récupérer et choisissez votre format. Utilisez **Changer de dossier** à côté de la sélection pour choisir le dossier local dans lequel enregistrer tous les titres de ce lot. **Ajouter aux téléchargements** lance la mise en file. Le dossier par défaut se définit dans **Paramètres**.

Collez un lien public de titre, d’album ou de playlist Spotify ou Deezer pour importer le catalogue. Choisissez le dossier et le format audio, puis cliquez sur **Télécharger la liste entière**. AudioForge recherche d’abord sur YouTube Music, puis sur YouTube et enfin sur SoundCloud. Il privilégie la correspondance du titre, de l’artiste et de la durée, puis la source officielle identifiable, la disponibilité d’une pochette et le débit audio annoncé. Le moteur récupère le meilleur flux audio disponible. Les MP3 reçoivent le titre, l’artiste et la pochette de la source lorsqu’elle est disponible.

L’analyse continue titre par titre. Les doublons sont ignorés et les titres dont la source reste incertaine sont signalés pour une sélection manuelle. L’arrêt de la préparation conserve les tâches déjà placées en file. Les playlists YouTube et SoundCloud disposent aussi d’une action **Télécharger la liste entière** qui charge automatiquement les pages restantes. Les catalogues Deezer sont parcourus jusqu’à la fin des pages publiques ou jusqu’à 2 000 entrées. Le catalogue Spotify donne accès aux titres renvoyés par sa page publique. Les réponses partielles identifiées sont signalées.

Dans **Bibliothèque**, retrouvez les téléchargements et conversions terminés, recherchez par titre, artiste ou playlist d’origine et ouvrez un fichier dans le lecteur associé sous Windows. L’écran utilise l’historique local d’AudioForge et n’indexe pas les dossiers du PC. Un fichier déplacé ou supprimé doit être remis à son emplacement pour être ouvert ou exporté.

Cochez les fichiers dans l’ordre souhaité et choisissez **Exporter en M3U8**. La playlist UTF-8 peut être ouverte dans VLC ou dans un autre lecteur compatible. Elle référence les médias sur le disque sans les recopier. Les chemins relatifs sont utilisés pour les fichiers situés dans le dossier d’export ou ses sous-dossiers. Les autres chemins sont absolus. AudioForge préserve tout fichier de playlist existant.

Depuis **Accueil**, **Importer une liste TXT ou M3U** charge des liens à vérifier avant analyse. Pour les fichiers M3U/M3U8 UTF-8, seuls les liens HTTPS des sources déjà prises en charge sont repris. Les chemins locaux et les commentaires sont ignorés. Les manifestes HLS sont refusés. L’analyse se fait par groupes de 25 liens maximum.

L’import musical, la recherche de sources et les listes de lecture reprennent des parcours de [Downtify](https://github.com/henriquesebastiao/downtify). AudioForge les implémente dans son moteur Windows sous licence MIT. Le catalogue sert à identifier les titres. Le fichier est récupéré depuis la source audio choisie.

## Développement Windows

Prérequis gratuits, à utiliser conformément à leurs licences :

- Node.js compatible avec les versions verrouillées de Vite et de Vitest (version utilisée : 26.13.0).
- Rust stable pour `x86_64-pc-windows-msvc` (version détectée : 1.98.1).
- Microsoft C++ Build Tools avec MSVC et un SDK Windows. Installés pour ce projet dans `.local/build-tools` et dans les dossiers partagés Microsoft du système pour le SDK.
- Runtime Microsoft Edge WebView2.

Instructions officielles : [prérequis Tauri Windows](https://v2.tauri.app/start/prerequisites/). Les scripts `setup:cpp:prepare` et `setup:cpp` permettent de récupérer puis vérifier le programme Microsoft signé. L'installation explicite `npm run setup:cpp -- --install` utilise l'élévation Windows normale, sans redémarrage automatique.

Les scripts desktop ajoutent le dossier `.cargo/bin` de l'utilisateur au PATH du processus et conservent le cache Cargo dans `.local/cargo`. `.npmrc` place également le cache npm dans le projet. Aucun changement du PATH système n'est nécessaire.

## Composants multimédias

**yt-dlp, FFmpeg/ffprobe et Deno sont préparés par AudioForge.** La première analyse de liens déclenche le téléchargement des composants manquants si nécessaire (environ 173 Mo sur une installation vierge), puis reprend l’analyse. Le panneau des composants permet aussi de lancer ou d’annuler cette préparation. L'application utilise les distributeurs GitHub et gyan.dev et les programmes `curl.exe` et `tar.exe` de Windows. Elle vérifie le SHA-256 de chaque archive et de chaque programme extrait, puis les enregistre dans `%LOCALAPPDATA%\fr.audioforge.desktop\tools`. Les versions, tailles et empreintes de [sources.lock.json](src-tauri/binaries/sources.lock.json) et [tool-lock.json](src-tauri/binaries/tool-lock.json) sont compilées dans AudioForge. L’utilisateur final peut utiliser l’application sans installer Python ni Node.js. Windows 10 version 1803 ou ultérieure est nécessaire.

Pour les tests et le développement, les mêmes fichiers peuvent être placés dans `src-tauri/binaries` :

```powershell
npm run tools:fetch
npm run tools:verify
```

Chaque archive est comparée au SHA-256 verrouillé, puis les exécutables sont à nouveau vérifiés avant chaque lancement par Rust. yt-dlp est autonome ; Deno sert aux extracteurs qui nécessitent un moteur JavaScript.

`npm run tools:pin` sert uniquement à la première sélection des releases et refuse d'écraser un verrou existant. Une mise à jour ultérieure exige une modification revue des sources et empreintes ; aucune mise à jour silencieuse.

FFmpeg/ffprobe utilisent désormais la release **9.0.2 Essentials Gyan**, URL contenant le numéro de version et SHA-256 verrouillé. Ce build relève de la **GPLv3**. AudioForge ne le redistribue pas : l'utilisateur le télécharge depuis gyan.dev par l'application. L'intégrité vérifiée ne prouve pas l'absence de vulnérabilités.

La release sélectionnée est acceptée par Windows. Les conversions MP3/M4A/Opus/FLAC/WAV, le multiplexage et la conservation d'un fichier existant sont validés par `npm run test:media`. Aucune protection système n'a été désactivée.

## Lancer et compiler l'application native

Sur ce PC, utiliser la [compilation isolée](docs/BUILD-ISOLE.md) : `npm run sandbox:prepare`, puis `npm run sandbox:open`. Le redémarrage a été effectué et Sandbox fonctionne. Le contrôle d'application bloquait certaines étapes d'une compilation complète directement sur l'hôte ; la compilation isolée conserve cette protection. Le 17 novembre 2026, une compilation complète (release et installateur NSIS) a toutefois réussi sur l'hôte, où Smart App Control est désormais signalé désactivé (`VerifiedAndReputablePolicyState` = 0, réglage non modifié par le projet). `npm run sandbox:status` affiche les résultats réels sans relancer le build.

Après mise en place des prérequis et validation des composants :

```powershell
npm run desktop:dev
npm run desktop:build
```

### Mettre à jour l'application installée

À partir d’AudioForge **0.1.1**, l’application vérifie les publications stables de GitHub en arrière-plan au démarrage. Lorsqu’une version plus récente est disponible, cliquez sur **Installer la mise à jour**. La file doit être au repos. AudioForge contrôle le SHA-256 et la signature liée à la version, puis lance l’installateur Windows et redémarre. Les réglages, l’historique et les fichiers restent dans leurs dossiers. En cas d’indisponibilité réseau, l’application reste utilisable et **À propos → Vérifier les mises à jour** relance la vérification.

Pour distribuer une mise à jour, alignez les versions de `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` et `src-tauri/tauri.conf.json`. Après signature Windows et essai de l’installateur, exécutez `node scripts/prepare-app-update.mjs <chemin-vers-installateur-signé>`. Le script vérifie la signature Windows, signe le paquet final avec Tauri et produit `latest.json`. Joignez l’installateur et le manifeste à la release GitHub stable `v<version>` désignée comme dernière version. La clé privée Tauri et son mot de passe restent dans le profil Windows, sous `%LOCALAPPDATA%\AudioForge-Release-Signing`. Le projet doit conserver une sauvegarde privée de ce trousseau pour signer les mises à jour suivantes.

### Mettre à jour une installation de développement

Après une modification, `npm run app:update` remplace la réinstallation :

1. refus si AudioForge n'est pas installé pour cet utilisateur, ou s'il est ouvert (un téléchargement en cours serait interrompu) ;
2. compilation de l'application et de son installateur NSIS sur ce PC ; en cas d'échec, la version installée n'est pas modifiée ;
3. installateur lancé en mode mise à jour de Tauri (`/P /UPDATE /R`) : barre de progression seule, aucune question, pas de désinstallation préalable, application relancée ;
4. contrôle que la version déclarée à Windows et le programme installé (SHA-256) correspondent à la compilation.

L'historique, les réglages et les composants de `%LOCALAPPDATA%\fr.audioforge.desktop` ne sont pas touchés. Le numéro de version reste celui de `tauri.conf.json`. Le contrôle final ignore uniquement les 3 octets du type de paquet que Tauri écrit dans la copie installée (`NSS`) et rétablit dans sa sortie de compilation (`UNK`). À la première exécution, Tauri télécharge NSIS 3.13 et `nsis_tauri_utils` depuis GitHub (empreintes contrôlées par Tauri) dans `%LOCALAPPDATA%\tauri\NSIS`. Cette commande sert au développement sur ce PC : elle ne publie rien et ne constitue pas une mise à jour pour les utilisateurs.

La configuration cible NSIS en français avec une installation par utilisateur. Le précédent essai Windows Sandbox de la **0.1.0** a produit les preuves `build-result.json`, `installed-smoke.json`, `build.log` et `SHA256SUMS.txt` dans `releases/0.1.0/`. Le comportement sur le PC hôte dépend des protections Windows actives.

WebView2 est configuré avec un bootstrapper téléchargé si nécessaire : une installation sans réseau n'est pas encore prise en charge lorsqu'il manque. Aucune signature payante n'est imposée ; les avertissements liés à une application non signée restent possibles. La distribution publique est à différer jusqu'aux tests natifs et à la revue des licences.

## Tests

```powershell
npm test
npm run build
$env:PLAYWRIGHT_BROWSERS_PATH = "$PWD\.local\browsers"
npx playwright install chromium
npm run test:ui
npm run test:media
npm run test:scripts
$env:CARGO_HOME = "$PWD\.local\cargo"
& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --manifest-path src-tauri/Cargo.toml --no-default-features --lib --locked
& "$env:USERPROFILE\.cargo\bin\cargo.exe" fmt --manifest-path src-tauri/Cargo.toml -- --check
```

Résultats actuels, compilation isolée du 16 novembre 2026 : 21 tests frontend, 21 tests Rust, un test d'intégration Rust couvrant cinq formats audio et 25 tests des scripts réussis. Les six tests navigateur précédents restent documentés séparément. Le test d'intégration utilise `--no-default-features --features native-media-tests --test native_media`. Les tests d'interface avec IPC simulé ne prouvent pas les parcours natifs complets ; l'essai de l'application installée vérifie séparément son démarrage, sa base et ses ressources. Les tests média génèrent leurs propres fichiers. Aucun test réseau réel ni téléchargement de bout en bout n'a encore été effectué.

Les captures des tests navigateur sont générées dans `test-results/`. Les versions npm et Rust sont verrouillées respectivement dans `package-lock.json` et `src-tauri/Cargo.lock`.

## Organisation

- `src/` : interface React, types, adaptateur IPC et tests.
- `src-tauri/src/` : domaine, stockage, sécurité, courtier réseau, processus, outils et file.
- `src-tauri/migrations/` : schéma SQLite versionné.
- `scripts/` : préparation des composants, lancement et essais média.
- `docs/` : architecture, sécurité, plan et preuves de validation.

Les fonctions prévues mais non terminées ou non vérifiées sont détaillées dans [VALIDATION.md](docs/VALIDATION.md). Le cahier des charges complet reste la référence et n'est pas remplacé par ce premier jalon.

## Préparation SignPath Foundation

La candidature gratuite a été envoyée ; SignPath Foundation en a confirmé la réception le 16 novembre 2026 et l'examen est en attente. Sa préparation est décrite dans [docs/signing/PREPARATION.md](docs/signing/PREPARATION.md), avec une signature manuelle, des modèles de politiques et un contrôle Authenticode. Les sources sont publiées sous licence MIT et la validation Windows GitHub a réussi. Le projet **n'est pas encore admis ou signé** ; les conditions et la revue des composants restent applicables. Voir [les vérifications de cette préparation](docs/signing/VALIDATION.md).
