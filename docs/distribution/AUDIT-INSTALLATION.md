# Audit du téléchargement et de l’installation Windows

Vérifications effectuées le 3 décembre 2026 sur la branche locale `feat/sans-binaires-externes`.

## Essais réalisés

| Parcours | Résultat |
| --- | --- |
| Archive.org vers le disque | Téléchargement du FLAC du domaine public `667: Double D`. Le moteur a contrôlé le format et la taille de 2 815 octets. La tâche est toujours terminée après réouverture de SQLite. |
| YouTube vers le disque | Le test d’intégration a analysé le média public de test, produit un MP3 et vérifié ses tags et sa pochette. |
| Composants sur un profil vierge | Téléchargement par le chemin d’installation réel, extraction et vérification SHA-256 de yt-dlp, FFmpeg, ffprobe et Deno. Les quatre programmes sont disponibles à la fin du test. |
| Premier usage | L’analyse d’un lien valide prépare les composants manquants puis reprend automatiquement. Un test avec IPC simulé vérifie l’ordre des appels. |
| Installateur NSIS x64 | Le paquet non signé a été construit et copié dans un Windows Sandbox vierge. Son empreinte a été vérifiée avant le lancement. Windows a bloqué l’exécution avec le message « Une stratégie de contrôle d’application a bloqué ce fichier ». |
| GitHub Releases | L’API publique renvoie une liste vide. La branche publiée `main` est à `1d476bc`. Le test Git d’écriture à blanc réussit depuis la configuration locale du projet avec le compte propriétaire. |
| Distribution publique | `npm run release:check` vérifie les notices et la composition du paquet. Le contrôle final signale la revue de redistribution MSVC et des notices comme ouverte. |

Les deux téléchargements utilisent le moteur Rust et sa file persistante. Le test de premier usage vérifie le parcours d’interface séparément.

## Suivi de la signature et de la redistribution

- **SignPath.** Relance envoyée le 3 décembre 2026 pour savoir si une préversion GitHub NSIS x64 non signée, clairement identifiée, répond au critère de diffusion préalable. La réponse de la fondation déterminera la suite. [Conditions de SignPath Foundation](https://signpath.org/terms)
- **Notices npm et Rust.** Le contrôle passe pour 9 paquets npm, 190 crates et 7 compléments. Les notices livrées renvoient aux versions exactes des quatre crates MPL-2.0. Les quatre archives sources ont été récupérées depuis crates.io et leurs SHA-256 correspondent à `Cargo.lock`. Les compléments incluent les textes du SDK WebView2 et de la bibliothèque standard Rust. [Inventaire](../../src-tauri/notices/inventory.json) · [Notices destinées aux utilisateurs](../../src-tauri/notices/THIRD_PARTY_NOTICES.txt)
- **Édition Microsoft.** L’installation locale de compilation correspond au produit `Microsoft.VisualStudio.Product.BuildTools` 17.14.37906.3. L’image GitHub Actions `windows-2025` documente Visual Studio Enterprise 2022. Le guide de Microsoft pose des conditions différentes selon l’édition et l’usage des Build Tools, notamment lorsque seule l’exception de compilation de dépendances open source s’applique. La revue du droit de redistribution porte sur la chaîne réellement employée et sur le contenu lié dans la version candidate. [Guide Microsoft](https://www.microsoft.com/licensing/guidance/Visual-Studio) · [Image GitHub Windows 2025](https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md)
- **Code lié au binaire.** Une nouvelle compilation locale, avec le verrou Cargo et la carte du lieur MSVC, confirme l’inclusion de modules provenant de `libcmt` et de `libvcruntime`. L’exécutable importe aussi l’Universal C Runtime de Windows. L’absence de `VCRUNTIME*.dll` dans les imports ne suffit donc pas à conclure sur les droits de redistribution du code incorporé.

## Priorités de livraison

1. **Vérifier le paquet sur un Windows vierge.** Le workflow Windows lance désormais l’installateur NSIS, vérifie le premier démarrage et la création de SQLite, puis attache l’empreinte SHA-256 du paquet au résumé du run. Rejouer aussi le parcours interactif sur Windows 10 et 11, du premier lien jusqu’au fichier dans le dossier choisi.
2. **Terminer la revue de redistribution et obtenir une signature de confiance.** L’exécutable importe le runtime universel de Windows et `dumpbin /dependents` ne liste pas de DLL `VCRUNTIME*.dll`. Cette inspection ne couvre pas le droit de redistribution du code lié dans le binaire. Conserver les protections Windows actives pendant les essais. [Conditions de redistribution Visual Studio](https://learn.microsoft.com/en-us/visualstudio/releases/2022/redistribution)
3. **Publier un seul installateur x64 et son empreinte sur GitHub.** Utiliser un nom d’actif stable comme `AudioForge-Windows-x64.exe` pour le bouton du README, puis retélécharger le fichier depuis la release publique et vérifier son empreinte avant de déclarer le lien prêt. [Liens vers un fichier de release GitHub](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases)
4. **Réduire le volume du premier téléchargement.** Une installation vierge récupère environ 173 Mo. Une préparation par source et format éviterait le téléchargement des outils externes pour les téléchargements natifs simples. Une réponse de plateforme qui exige une connexion doit être affichée distinctement d’un problème d’installation.

Le parcours visé tient en un seul fichier à télécharger et à ouvrir. L’assistant français NSIS et les confirmations éventuelles de Windows restent visibles. WebView2 est pris en charge par l’installateur lorsqu’il manque. Internet est nécessaire à la première préparation des composants et aux téléchargements de médias. [Options Windows de Tauri](https://v2.tauri.app/distribute/windows-installer/)
