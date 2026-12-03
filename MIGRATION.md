# Migration sans exécutables externes

Objectif : remplacer `yt-dlp`, Deno, `ffmpeg` et `ffprobe` par du code Rust intégré, sans changer ce que l'utilisateur voit ni ce qu'il peut faire. La branche `feat/sans-binaires-externes` porte ce travail.

**État au 19 novembre 2026 : étape 1 arrêtée à un jalon de décision.** Wikimedia Commons et Archive.org n'utilisent plus `yt-dlp`. Vimeo et YouTube ne peuvent pas être remplacés proprement : voir [Blocage : Vimeo et YouTube](#blocage--vimeo-et-youtube). Ils passent encore par `yt-dlp`, et les conversions par `ffmpeg` hors des cas WAV, FLAC et Opus déjà internes.

## Blocage : Vimeo et YouTube

Constats du 19 novembre 2026, avec `yt-dlp` 2026.10.26 :

- **Pages `vimeo.com/<id>`.** `yt-dlp` échoue déjà sans compte, y compris sur *Big Buck Bunny* (`vimeo.com/1084537`, CC BY) : « The web client only works when logged-in ». Le client `android` ne peut pas obtenir de jeton sans session existante. AudioForge ne peut donc déjà plus analyser ces liens.
- **Lecteur `player.vimeo.com/video/<id>`.** `yt-dlp` y obtient des MP4 complets jusqu'en 720p et des flux HLS à pistes séparées. Sa configuration publique répond pourtant `403` avec une page « Sorry » à un client qui s'identifie comme AudioForge. `yt-dlp` se présente comme Chrome.
- **YouTube.** `yt-dlp` exécute déjà le code JavaScript du lecteur avec Deno pour résoudre les signatures et le paramètre `n`. Ces protections visent précisément les clients non officiels et évoluent souvent.

Un remplacement intégré devrait donc se faire passer pour un navigateur et contourner des mesures destinées à écarter ce type de client. Cette voie n'est pas suivie sans décision explicite, et elle resterait fragile.

## Ce qui est remplacé

| Fonction | Avant | Maintenant |
| --- | --- | --- |
| Pages `commons.wikimedia.org/wiki/File:…` | `yt-dlp` | [`extractors/wikimedia.rs`](src-tauri/src/extractors/wikimedia.rs), API MediaWiki `imageinfo` et `videoinfo` |
| Fichiers `upload.wikimedia.org/wikipedia/commons/…` | `yt-dlp` (extracteur générique) | même module, requête `HEAD` puis transfert direct |
| Archive.org `details/`, `embed/`, `download/` | `yt-dlp` | [`extractors/archive.rs`](src-tauri/src/extractors/archive.rs), API `metadata` |
| Transfert HTTPS | `yt-dlp` | [`net.rs`](src-tauri/src/net.rs), WinHTTP de Windows via le courtier réseau existant |

Aucune dépendance nouvelle : WinHTTP et `windows-sys` étaient déjà utilisés. `THIRD_PARTY_LICENSES.md` n'a donc pas changé à cette étape.

## Fonctionnement

- **Extracteurs.** Chaque site implémente le trait `Extractor` : `handles` reconnaît un lien sans réseau, `analyze` renvoie le média ou une page de playlist, `stream` choisit le fichier à transférer. Un site cassé n'affecte pas les autres. Un lien qu'aucun extracteur ne reconnaît renvoie `EXTRACTOR_UNSUPPORTED`, et le moteur le confie encore à `yt-dlp` pendant la migration.
- **Réseau.** Toutes les requêtes passent par le courtier `CONNECT`, qui refuse les adresses non publiques. Chaque redirection est suivie une par une, cinq au plus, et doit rester en HTTPS sur un hôte autorisé par l'extracteur. Les réponses JSON sont limitées à 16 Mio, sans cookies ni authentification.
- **Téléchargement.** Le fichier est créé sans jamais en écraser un autre. Sa taille est comparée à celle annoncée par le site, et Archive.org la fournit avant le transfert. En cas de coupure, le transfert reprend par plages (`Range`, contrôlé par `If-Range` et `Content-Range`), trois fois au plus. En cas d'échec ou d'annulation, le fichier partiel est supprimé.
- **Choix du fichier.** Même règle que `bestaudio/best` et `bestvideo[height<=N]` : un fichier audio seul est préféré pour l'audio, l'original avant les copies transcodées. Pour la vidéo, le conteneur demandé passe en premier, puis un conteneur publiable tel quel (MP4, MOV, WebM, MKV), puis la hauteur.
- **Progression.** Les mêmes lignes `AF_PROGRESS` qu'avec `yt-dlp` remontent à la file, donc à l'interface.

## Identités conservées

Les clés d'historique et de détection des doublons restent celles de `yt-dlp` 2026.10.26, vérifiées sur les mêmes liens :

| Lien | Clé |
| --- | --- |
| Page Commons | `wikimedia:<identifiant de page>`, par exemple `wikimedia:88799103` |
| Élément Archive.org à un seul fichier | `archiveorg:<élément>` |
| Entrée de playlist Archive.org | `archiveorg:<élément>/<fichier original>` |
| Fichier `upload.wikimedia.org` ou `archive.org/download/…` | aucune clé : le lien exact sert d'identité, comme avec l'extracteur générique |

## Différences de comportement connues

- **Playlists Archive.org.** Chaque entrée reçoit son propre lien, `details/<élément>/<fichier>`. Avec `yt-dlp`, toutes les entrées renvoyaient le lien de l'élément. Les clés ne changent pas.
- **Auteur Archive.org.** Le champ `creator` de l'élément est affiché à la place de `uploader`, qui contient souvent une adresse électronique.
- **Formats proposés.** Seuls les conteneurs que la suite du traitement sait lire sont proposés : MP4, M4V, MOV, WebM, MKV, OGV, MP3, M4A, Ogg, OGA, Opus, FLAC, WAV, AAC et MKA. `yt-dlp` proposait aussi MPG, AVI, WMV ou FLV. Les originaux MPG d'Archive.org ne sont donc plus proposés. Leurs copies MP4 et OGV le restent.
- **Vidéo « Original ».** Un fichier publiable est préféré à un fichier plus haut. Pour `Popeye_forPresident`, la vidéo MP4 en 240p remplace l'OGV en 304p, que le contrôle final refusait.
- **Limite de qualité.** Pour ces deux sites, une hauteur maximale ne fait plus passer le téléchargement par `yt-dlp`.

## Mettre à jour un extracteur

1. Enregistrer la réponse actuelle de l'API sur un lien public et comparer ses champs avec ceux lus dans le module. Les champs utilisés sont listés en tête de chaque fichier.
2. Corriger la lecture et mettre à jour le jeu de données réduit du test unitaire du module (`bumper()`, `popeye()` ou `election()`).
3. Relancer les tests réseau du site, désactivés par défaut :

   ```powershell
   cargo test --offline --manifest-path src-tauri/Cargo.toml --no-default-features --features native-media-tests --test native_media -- --ignored network_
   ```

Pour ajouter un site : créer un module dans `extractors/`, implémenter `Extractor`, l'ajouter à `EXTRACTORS`, déclarer ses hôtes autorisés et garder le format de clé de `yt-dlp` (`<extracteur en minuscules>:<identifiant>`).

## Limites connues

- **Reprise par plages.** Écrite, et sa lecture de `Content-Range` est testée. Elle n'a pas encore été vérifiée sur un transfert réellement interrompu.
- **WAV enrichis.** La sonde interne refuse les WAV Broadcast avec des blocs supplémentaires ou sans octet de remplissage, par exemple `10.wav` de l'élément Archive.org `CohPmFn10510Joshua`, enregistré par Logic Pro. `ffprobe` reste alors nécessaire. À traiter à l'étape 3.
- **Autres liens Wikimedia.** Les copies `…/transcoded/…` collées directement et les pages hors de `commons.wikimedia.org` passent encore par `yt-dlp`.

## Vérifications

Exécutées le 19 novembre 2026 sur Windows 11 x64 :

- `cargo test --lib` : 46 tests réussis, 1 ignoré, celui de la corbeille, lancé seulement sur demande.
- Tests d'intégration hors réseau : 4 réussis.
- Tests réseau : 6 réussis.
  - Fichier Opus de Commons, par son lien direct puis par sa page : jusqu'à l'historique sans aucun des quatre exécutables, empreinte SHA-256 identique.
  - Page vidéo Commons : même clé, même titre, même auteur, même durée et mêmes hauteurs que `yt-dlp`.
  - Élément Archive.org `cow-667` : FLAC original jusqu'à l'historique sans aucun exécutable.
  - Playlist `Election_Ads` : dix entrées aux liens distincts et aux clés de `yt-dlp`.
  - Clip WebM de Commons : extraction audio d'origine, sans `yt-dlp` ni Deno.
- `cargo clippy --all-targets` avec l'application complète : aucun avertissement dans le code de cette étape.

Non vérifié à cette étape : l'application installée.

## Étapes suivantes

1. **Décision sur Vimeo et YouTube**, voir le blocage ci-dessus.
2. Remplacement de `ffmpeg` : conversions, extraction de l'audio d'origine, MP4 compatible, MKV et WebM.
3. Remplacement de `ffprobe` : contrôles automatiques après chaque export.
4. Bascule : retrait des quatre exécutables et de leur installation, puis essais de l'application installée.
