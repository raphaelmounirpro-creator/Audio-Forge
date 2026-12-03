# Audit de performance AudioForge 0.1.7

L’audit porte sur les grandes playlists, le démarrage, l’interface et les dépendances npm. Les mesures comparent les builds locaux 0.1.6 et 0.1.7 et les parcours couverts par les tests.

## Corrections livrées

| Constat | Correction | Vérification |
|---|---|---|
| Une relance recherchait un flux audio avant de déceler un fichier déjà présent. | AudioForge vérifie d’abord l’identifiant Spotify ou Deezer, le format et la présence du fichier. | Sur 100 titres simulés, 73 fichiers identifiés sont ignorés et seules 27 recherches sont lancées. La suppression d’un fichier ou le choix d’un autre format autorise une nouvelle recherche. |
| La récupération des tâches interrompues désérialisait tout l’historique avant le chargement de la file. | SQLite sélectionne les tâches susceptibles d’avoir été interrompues. Le chargement de la file lit l’historique complet une fois. | Sur 5 000 entrées synthétiques, la requête de récupération renvoie les deux tâches concernées. Les tests de redémarrage vérifient leur état et la conservation des données. |
| Tailwind générait des utilitaires que l’interface, écrite en CSS dédié, n’utilisait pas. | La détection automatique des utilitaires a été désactivée. Les styles de base et le CSS propre à AudioForge sont conservés. | Le fichier CSS de production passe de 25 405 à 21 243 octets, soit 16 % de moins avant compression. |

Un ancien téléchargement reçoit son identifiant de catalogue lorsqu’AudioForge le rapproche de sa source déjà connue. Les nouvelles tâches préparées automatiquement depuis un catalogue conservent cet identifiant dès leur mise en file.

## Points relevés

- Le registre npm signale 13 dépendances directes avec une version plus récente. L’audit npm remonte zéro vulnérabilité connue pour l’arbre vérifié, développement inclus. Une montée de version Tauri mérite un essai coordonné de JavaScript, Rust et de l’installateur Windows.
- yt-dlp est verrouillé sur 2026.10.26 alors que la dernière version stable vérifiée est 2026.11.23. FFmpeg et ffprobe sont verrouillés sur 9.0.2 Essentials alors que Gyan publie 9.1. Deno est à jour en 2.9.8. Pour faire évoluer les verrous, il reste à vérifier les empreintes des archives et à tester les sources audio, les conversions et le téléchargement des composants sur un profil vierge. [Versions yt-dlp](https://github.com/yt-dlp/yt-dlp/releases) · [Versions FFmpeg Essentials](https://github.com/GyanD/codexffmpeg/releases) · [Versions Deno](https://github.com/denoland/deno/releases)
- L’index SQLite `downloads_source` ne sert à aucune requête actuelle d’AudioForge. Son retrait relève d’une migration de schéma complète.
- Lors d’un premier import, la disponibilité des sources et les réponses de YouTube Music, YouTube et SoundCloud restent déterminantes. Le contrôle SHA‑256 des exécutables s’effectue toujours avant leur utilisation.
- Le contrôle de distribution Windows attend toujours la validation de la redistribution du runtime MSVC. GitHub ne présente aucune release stable pour AudioForge lors de cet audit.
