# Confidentialité d'AudioForge — projet de politique

Ce document décrit la version de développement et doit être relu avant publication d'une version signée.

## Données locales

Les préférences, la file et l'historique sont conservés dans une base SQLite locale. Les URL sources, titres et chemins peuvent y figurer. Les fichiers téléchargés sont enregistrés dans le dossier choisi. La base n'est pas chiffrée par AudioForge. Effacer une entrée d'historique ne supprime pas son fichier.

## Connexions

AudioForge n'intègre ni compte utilisateur, télémétrie ni service cloud AudioForge. L'analyse et le téléchargement établissent des connexions avec les plateformes et infrastructures de diffusion nécessaires au lien demandé. Ces services reçoivent notamment les informations réseau habituelles, dont l'adresse IP. Ne pas placer de liens confidentiels dans l'historique si ce stockage local ne convient pas.

L’import de catalogues consulte les pages publiques de Spotify ou de Deezer. Lorsque l’aperçu Spotify est incomplet, AudioForge ouvre le lecteur web public en arrière-plan dans un profil de navigation temporaire et indépendant. Après déclenchement par l’utilisateur, la préparation automatique envoie le titre et l’artiste à YouTube Music, puis à YouTube ou à SoundCloud si nécessaire. La recherche manuelle consulte YouTube. Les métadonnées des tâches lancées rejoignent l’historique local.

À la première analyse de liens ou après un clic sur « Télécharger et vérifier », AudioForge récupère en HTTPS les composants manquants. yt-dlp et Deno proviennent de GitHub et de ses serveurs de fichiers. FFmpeg et ffprobe proviennent de gyan.dev. Ces distributeurs reçoivent les informations réseau habituelles, dont l’adresse IP. L’installateur peut télécharger le runtime Microsoft WebView2 s’il manque. Les conditions des plateformes, des distributeurs et de Microsoft s’appliquent séparément.

Les services de signature et d'intégration concernent la maintenance du projet. Ils ne sont pas nécessaires pour utiliser le logiciel une fois installé. Aucun jeton de signature ou secret de maintenance n'est distribué avec l'application.

Au démarrage, AudioForge consulte le manifeste public des versions sur GitHub. Le téléchargement de l’installateur commence après un clic sur « Installer la mise à jour ». GitHub reçoit les informations réseau habituelles, dont l’adresse IP. L’application n’envoie à GitHub ni historique ni données sur les téléchargements lors de cette vérification.

## Environnement isolé

Les données du disque jetable de Windows Sandbox sont supprimées à sa fermeture. Les fichiers copiés dans le dossier d'export partagé restent sur le PC hôte. Si l'utilisateur autorise le presse-papiers partagé, son contenu devient accessible aux applications de Sandbox.

## État de vérification

Les politiques des composants tiers et du runtime, les données des diagnostics et les limites de protection réseau doivent être revues avant toute distribution publique de l'installateur. Cette politique ne vaut pas attestation juridique ou audit complet de confidentialité.
