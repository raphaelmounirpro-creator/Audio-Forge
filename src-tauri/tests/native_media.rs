#![cfg(feature = "native-media-tests")]
use audioforge_lib::{domain::DownloadRequest, engine, process, tools::Tools};
use std::{path::PathBuf, time::Duration};

#[tokio::test]
#[cfg(windows)]
#[ignore = "diagnostique la recherche de sources publiques et ne télécharge aucun fichier"]
async fn network_spotify_source_diagnosis() {
    let url = std::env::var("AUDIOFORGE_SPOTIFY_TEST_PLAYLIST").unwrap();
    let names = std::env::var("AUDIOFORGE_SPOTIFY_TEST_TRACKS").unwrap();
    let (_sender, mut cancel) = tokio::sync::watch::channel(false);
    let mut catalog = audioforge_lib::catalog::import(&url, &mut cancel).await.unwrap();
    let tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let mut tasks = tokio::task::JoinSet::new();
    for name in names.split('|').take(6) {
        let index = catalog.tracks.iter().position(|track| track.title.starts_with(name))
            .unwrap_or_else(|| panic!("Titre attendu : {name}"));
        let track = catalog.tracks.remove(index);
        let tools = tools.clone();
        tasks.spawn(async move {
            let (_sender, mut cancel) = tokio::sync::watch::channel(false);
            let result = audioforge_lib::music_match::resolve(&tools, &track, &mut cancel).await;
            match result {
                Ok(Some(source)) => eprintln!("{} : {}", track.title, source.url),
                Ok(None) => eprintln!("{} : aucune source confirmée", track.title),
                Err(error) => eprintln!("{} : {}", track.title, error.message),
            }
        });
    }
    while let Some(task) = tasks.join_next().await {
        task.unwrap();
    }
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "lit uniquement les métadonnées publiques de la playlist fournie"]
async fn network_spotify_playlist_reports_public_total() {
    let url = std::env::var("AUDIOFORGE_SPOTIFY_TEST_PLAYLIST").unwrap();
    let expected: usize = std::env::var("AUDIOFORGE_SPOTIFY_TEST_TOTAL").unwrap().parse().unwrap();
    let (_sender, mut cancel) = tokio::sync::watch::channel(false);
    let catalog = audioforge_lib::catalog::import(&url, &mut cancel).await.unwrap();
    eprintln!("Spotify : {} titres importés sur {}", catalog.tracks.len(), expected);
    assert_eq!(catalog.total_tracks, Some(expected));
    assert_eq!(catalog.partial, catalog.tracks.len() < expected);
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "lit les catalogues publics et télécharge automatiquement une source de Skyward sous CC BY 4.0"]
async fn network_music_catalogs_and_source_search() {
    use audioforge_lib::{
        catalog, music_match,
        domain::{Settings, Status, TrackTags},
        queue::Queue,
        storage::Storage,
    };

    let tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let (_sender, mut cancel) = tokio::sync::watch::channel(false);
    let spotify = catalog::import("https://open.spotify.com/album/7o6CmwqbQ4epcwULBagSaM", &mut cancel).await.unwrap();
    let track = spotify.tracks.iter().find(|track| track.title == "Skyward").unwrap();
    let deezer = catalog::import("https://www.deezer.com/fr/album/302127", &mut cancel).await.unwrap();
    assert!(deezer.tracks.iter().any(|track| track.title == "One More Time"));
    // Official upload of Skyward by Scott Buckley under CC BY 4.0.
    let picked = music_match::resolve(&tools, track, &mut cancel).await.unwrap().expect("source CC-BY 4.0 attendue");
    eprintln!("Source retenue : {}", picked.url);
    assert!([
        "https://music.youtube.com/watch?v=vf91RaIKn_w",
        "https://www.youtube.com/watch?v=3YrKrmI3f3M",
        "https://soundcloud.com/scottbuckley/skyward",
    ].contains(&picked.url.as_str()));
    let cover = picked.music.thumbnail.expect("pochette fournie par la source");
    let profile = tempfile::tempdir().unwrap();
    let chosen = profile.path().join("Titres");
    std::fs::create_dir(&chosen).unwrap();
    let queue = Queue::new(
        Storage::open(&profile.path().join("tasks.sqlite")).unwrap(),
        tools,
        Settings {
            destination: profile.path().display().to_string(),
            audio_format: "mp3".into(),
            video_format: "mp4".into(),
            mp3_bitrate: 192,
            concurrency: 1,
            metadata: true,
        },
        |_| {},
    ).unwrap();
    let task = queue.enqueue(DownloadRequest {
        url: picked.url.clone(),
        title: track.title.clone(),
        kind: "audio".into(),
        format: "mp3".into(),
        quality: 0,
        bitrate: 192,
        destination: chosen.display().to_string(),
        metadata: true,
        tags: Some(TrackTags {
            title: track.title.clone(), artist: track.artist.clone(),
            cover: Some(audioforge_lib::domain::Cover::Thumbnail { url: cover }),
        }),
    }, false).unwrap();
    queue.start();
    let result = tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            let task = queue.tasks().unwrap().remove(0);
            if task.status.terminal() {
                return task;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }).await.expect("la file doit finir le téléchargement");
    assert_eq!(result.status, Status::Completed, "{:?}", result.error);
    let path = queue.path(&task.id).unwrap();
    assert_eq!(path.parent(), Some(std::fs::canonicalize(chosen).unwrap().as_path()));
    assert_eq!(path.extension().unwrap(), "mp3");
    let bytes = std::fs::read(path).unwrap();
    assert!(bytes.iter().take(262144).copied().collect::<Vec<_>>().windows(4).any(|bytes| bytes == b"APIC"));
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "télécharge un titre de Scott Buckley sous CC-BY 4.0 et analyse une playlist publique"]
async fn network_soundcloud_public_track_and_playlist_are_recognized() {
    let tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let (_sender, mut cancel) = tokio::sync::watch::channel(false);
    let track = engine::analyze(&tools, "https://soundcloud.com/scottbuckley/skyward", 1, &mut cancel).await.unwrap();
    assert!(track.title.contains("Skyward"));
    assert!(track.formats.iter().any(|format| format.audio));
    let output = tempfile::tempdir().unwrap();
    let request = DownloadRequest {
        url: track.url,
        title: track.title,
        kind: "audio".into(),
        format: "mp3".into(),
        quality: 0,
        bitrate: 192,
        destination: output.path().display().to_string(),
        metadata: true,
        tags: None,
    };
    let downloaded = engine::download(&tools, &request, output.path(), &mut cancel, |_| {}).await.unwrap();
    let audio = engine::convert(&tools, &downloaded, &request, output.path(), &mut cancel).await.unwrap();
    engine::validate_output(&tools, &audio, &request, &mut cancel).await.unwrap();
    let playlist = engine::analyze(&tools, "https://soundcloud.com/pro-tunes/sets/ambient-music-playlist", 1, &mut cancel).await.unwrap();
    assert!(playlist.is_playlist);
    assert!(!playlist.entries.is_empty(), "la playlist doit fournir des liens publics utilisables");
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "télécharge les composants verrouillés dans un profil temporaire vierge"]
async fn network_fresh_profile_installs_all_verified_tools() {
    use audioforge_lib::install::{curl_fetch, install, sources};

    let profile = tempfile::tempdir().unwrap();
    let tools = Tools::load(profile.path().join("tools"));
    let (_sender, mut cancel) = tokio::sync::watch::channel(false);
    let pinned = sources();
    assert!(tools.status().iter().all(|tool| !tool.ready));
    install(&tools, &pinned, &mut cancel, curl_fetch, |step| {
        if step.stage != "download" {
            eprintln!("{} : {}", step.repository, step.stage);
        }
    })
    .await
    .expect("installation des composants verrouillés");
    for tool in tools.status() {
        assert!(tool.ready, "{} : {}", tool.name, tool.detail);
    }
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "télécharge un média public CC0 depuis Wikimedia Commons"]
async fn network_wikimedia_download_reaches_persistent_history() {
    // CC0, Ryan Junell et Creative Commons, URL stable du fichier original.
    let url = "https://upload.wikimedia.org/wikipedia/commons/3/38/CC_BY-SA_video_bumper.webm";
    let root = tempfile::tempdir().unwrap();
    let original_tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let converters = root.path().join("converters");
    std::fs::create_dir(&converters).unwrap();
    for name in ["ffmpeg", "ffprobe"] {
        let binary = original_tools.verified(name).unwrap();
        let destination = converters.join(format!("{name}.exe"));
        if std::fs::hard_link(&binary, &destination).is_err() {
            std::fs::copy(binary, destination).unwrap();
        }
    }
    let tools = Tools::load(converters);
    assert!(tools.verified("yt-dlp").is_err());
    assert!(tools.verified("deno").is_err());
    verify_commons_audio_queue(
        tools,
        root.path(),
        url,
        "CC_BY-SA_video_bumper",
        "webm",
        "mka",
    )
    .await;
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "télécharge un fichier Opus CC0 depuis Wikimedia Commons"]
async fn network_wikimedia_opus_reaches_history_without_any_media_tools() {
    // CC0, Arlo Barnes.
    let url = "https://upload.wikimedia.org/wikipedia/commons/a/ad/Inherently_funny_word.opus";
    let root = tempfile::tempdir().unwrap();
    let tools = Tools::load(root.path().join("no-executables"));
    for name in ["yt-dlp", "deno", "ffmpeg", "ffprobe"] {
        assert!(tools.verified(name).is_err());
    }
    let path = verify_commons_audio_queue(
        tools,
        root.path(),
        url,
        "Inherently_funny_word",
        "opus",
        "opus",
    )
    .await;
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len(), 900_394);
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "e4730fe66ec7d576d83052ea92c7997eaae3f51976284a324f81469f849edffe"
    );
}

#[cfg(windows)]
fn no_media_tools(root: &std::path::Path) -> Tools {
    let tools = Tools::load(root.join("no-executables"));
    for name in ["yt-dlp", "deno", "ffmpeg", "ffprobe"] {
        assert!(tools.verified(name).is_err());
    }
    tools
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "télécharge un fichier Opus CC0 depuis sa page Wikimedia Commons"]
async fn network_commons_page_reaches_history_without_any_media_tools() {
    // Same CC0 file as the direct upload test, reached through its page.
    let url = "https://commons.wikimedia.org/wiki/File:Inherently_funny_word.opus";
    let root = tempfile::tempdir().unwrap();
    let tools = no_media_tools(root.path());
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let media = engine::analyze(&tools, url, 1, &mut cancel).await.unwrap();
    assert_eq!(media.url, url);
    assert_eq!(media.media_key, Some(format!("wikimedia:{}", media.id)));
    assert!(media.id.parse::<u64>().is_ok(), "{}", media.id);
    let path = verify_commons_audio_queue(tools, root.path(), url, &media.title, "opus", "opus").await;
    use sha2::{Digest, Sha256};
    assert_eq!(
        format!("{:x}", Sha256::digest(std::fs::read(path).unwrap())),
        "e4730fe66ec7d576d83052ea92c7997eaae3f51976284a324f81469f849edffe"
    );
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "analyse une page vidéo CC BY-SA de Wikimedia Commons"]
async fn network_commons_video_page_matches_the_yt_dlp_identity_and_heights() {
    let url = "https://commons.wikimedia.org/wiki/File:CC_BY-SA_video_bumper.webm";
    let root = tempfile::tempdir().unwrap();
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let media = engine::analyze(&no_media_tools(root.path()), url, 1, &mut cancel)
        .await
        .unwrap();
    // Values recorded with yt-dlp 2026.10.26 on the same page.
    assert_eq!(media.media_key.as_deref(), Some("wikimedia:88799103"));
    assert_eq!(media.title, "CC BY-SA video bumper");
    assert_eq!(media.creator.as_deref(), Some("Eatcha"));
    assert_eq!(media.duration, Some(4.978));
    let mut heights: Vec<_> = media.formats.iter().filter_map(|f| f.height).collect();
    heights.sort_unstable();
    heights.dedup();
    assert_eq!(heights, [240, 360, 480, 1080]);
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "télécharge un fichier FLAC de 3 Kio du domaine public depuis Archive.org"]
async fn network_archive_item_reaches_history_without_any_media_tools() {
    // Public Domain Mark 1.0, one original FLAC with an MP3 derivative.
    let url = "https://archive.org/details/cow-667";
    let root = tempfile::tempdir().unwrap();
    let tools = no_media_tools(root.path());
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let media = engine::analyze(&tools, url, 1, &mut cancel).await.unwrap();
    assert_eq!(media.media_key.as_deref(), Some("archiveorg:cow-667"));
    assert_eq!(media.creator.as_deref(), Some("Cow Of Wretchedness"));
    let path = verify_commons_audio_queue(tools, root.path(), url, "667: Double D", "flac", "flac").await;
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len(), 2815, "the original file, not its MP3 derivative");
    assert_eq!(&bytes[..4], b"fLaC");
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "analyse une playlist du domaine public sur Archive.org"]
async fn network_archive_playlist_lists_one_link_per_entry() {
    let url = "https://archive.org/details/Election_Ads";
    let root = tempfile::tempdir().unwrap();
    let tools = no_media_tools(root.path());
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let playlist = engine::analyze(&tools, url, 1, &mut cancel).await.unwrap();
    assert!(playlist.is_playlist);
    assert_eq!(playlist.entries.len(), 10);
    let links: std::collections::HashSet<_> = playlist.entries.iter().map(|e| &e.url).collect();
    assert_eq!(links.len(), 10, "each entry keeps its own link");
    let entry = &playlist.entries[0];
    assert_eq!(entry.media_key.as_deref(), Some(format!("archiveorg:{}", entry.id).as_str()));
    let media = engine::analyze(&tools, &entry.url, 1, &mut cancel).await.unwrap();
    assert_eq!(media.media_key, entry.media_key);
    assert!(media.formats.iter().any(|f| f.ext == "mp4" && f.height == Some(240)));
}

#[cfg(windows)]
async fn verify_commons_audio_queue(
    tools: Tools,
    root: &std::path::Path,
    url: &str,
    title: &str,
    input_ext: &str,
    output_ext: &str,
) -> PathBuf {
    use audioforge_lib::{
        domain::{Settings, Status},
        queue::Queue,
        storage::Storage,
    };
    let database = root.join("audioforge.sqlite");
    let destination = root.display().to_string();
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let media = engine::analyze(&tools, url, 1, &mut cancel).await.unwrap();
    assert!(!media.is_playlist);
    assert_eq!(media.title, title);
    assert!(media.formats.iter().any(|f| f.ext == input_ext), "{:?}", media.formats);
    let queue = Queue::new(
        Storage::open(&database).unwrap(),
        tools.clone(),
        Settings {
            destination: destination.clone(),
            audio_format: "mp3".into(),
            video_format: "mp4".into(),
            mp3_bitrate: 192,
            concurrency: 1,
            metadata: true,
        },
        |_| {},
    )
    .unwrap();
    queue.remember_analysis(&media).unwrap();
    let request = DownloadRequest {
        url: url.into(),
        title: media.title,
        kind: "audio".into(),
        format: "original".into(),
        quality: 0,
        bitrate: 192,
        destination,
        metadata: true,
        tags: None,
    };
    let task_id = queue.enqueue(request.clone(), false).unwrap().id;
    queue.start();
    let task = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let task = queue.tasks().unwrap().remove(0);
            if task.status.terminal() {
                break task;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("temps maximal du téléchargement dépassé");
    assert_eq!(task.status, Status::Completed, "{:?}", task.error);
    let path = queue.path(&task_id).unwrap();
    assert_eq!(path.extension().unwrap(), output_ext);
    engine::validate_output(&tools, &path, &request, &mut cancel)
        .await
        .unwrap();
    let reopened = Storage::open(&database).unwrap().tasks().unwrap().remove(0);
    assert_eq!(reopened.id, task_id);
    assert_eq!(reopened.status, Status::Completed);
    assert_eq!(reopened.path, task.path);
    path
}

#[tokio::test]
async fn native_service_converts_and_validates_all_audio_formats() {
    let tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let root = tempfile::tempdir().unwrap();
    let no_tools = Tools::load(root.path().join("no-executables"));
    let source = root.path().join("source.wav");
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let args = [
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-n",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=0.5",
        "-c:a",
        "pcm_s16le",
        &source.display().to_string(),
    ]
    .map(String::from);
    process::run(
        &tools.verified("ffmpeg").unwrap(),
        &args,
        None,
        &mut cancel,
        Duration::from_secs(20),
        |_| {},
    )
    .await
    .unwrap();
    for format in ["mp3", "m4a", "opus", "flac", "wav"] {
        let work = root.path().join(format);
        std::fs::create_dir(&work).unwrap();
        let request = DownloadRequest {
            url: "https://vimeo.com/1".into(),
            title: "Essai local é".into(),
            kind: "audio".into(),
            format: format.into(),
            quality: 0,
            bitrate: 192,
            destination: root.path().display().to_string(),
            metadata: true,
            tags: None,
        };
        let path = engine::convert(&tools, &source, &request, &work, &mut cancel)
            .await
            .unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 0);
        engine::probe(&tools, &path, &mut cancel).await.unwrap();
        if matches!(format, "opus" | "flac" | "wav") {
            let report = engine::validate_output(&no_tools, &path, &request, &mut cancel)
                .await
                .unwrap();
            let args = [
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "json",
                &path.display().to_string(),
            ]
            .map(String::from);
            let legacy = process::run(
                &tools.verified("ffprobe").unwrap(),
                &args,
                None,
                &mut cancel,
                Duration::from_secs(20),
                |_| {},
            )
            .await
            .unwrap();
            let legacy: serde_json::Value = serde_json::from_str(&legacy).unwrap();
            let duration: f64 = legacy["format"]["duration"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            assert!(
                (report.duration.unwrap() - duration).abs() < 0.000_001,
                "{format}"
            );
        }
        let before = std::fs::read(&path).unwrap();
        let duplicate = engine::convert(&tools, &source, &request, &work, &mut cancel)
            .await
            .unwrap_err();
        assert_eq!(duplicate.code, "FILE_EXISTS");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[tokio::test]
async fn native_pcm_conversion_reaches_history_without_media_executables() {
    use audioforge_lib::{
        domain::{OutputOptions, Settings, Status},
        queue::Queue,
        storage::Storage,
    };
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("tasks.sqlite");
    let source = root.path().join("source.wav");
    let mut input = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    input.extend_from_slice(&8_000u32.to_le_bytes());
    input.extend_from_slice(&8_000u32.to_le_bytes());
    input.extend_from_slice(b"\x01\0\x08\0data\x04\0\0\0\0\x40\x80\xff");
    std::fs::write(&source, &input).unwrap();
    let destination = root.path().display().to_string();
    let tools = Tools::load(root.path().join("no-executables"));
    assert!(tools.verified("ffprobe").is_err());
    assert!(tools.verified("ffmpeg").is_err());
    let queue = Queue::new(
        Storage::open(&database).unwrap(),
        tools,
        Settings {
            destination: destination.clone(),
            audio_format: "wav".into(),
            video_format: "mp4".into(),
            mp3_bitrate: 192,
            concurrency: 1,
            metadata: false,
        },
        |_| {},
    )
    .unwrap();
    let queued = queue
        .enqueue_local(
            OutputOptions {
                kind: "audio".into(),
                format: "wav".into(),
                quality: 0,
                bitrate: 192,
                destination,
                metadata: true,
            },
            &source,
        )
        .unwrap();
    queue.start();
    let task = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let task = queue.tasks().unwrap().remove(0);
            if task.status.terminal() {
                break task;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(task.status, Status::Completed, "{:?}", task.error);
    assert_eq!(task.details.duration, Some(4.0 / 8_000.0));
    let output = std::fs::read(queue.path(&queued.id).unwrap()).unwrap();
    assert_eq!(&output[34..36], &[16, 0]);
    assert_eq!(&output[36..40], b"LIST");
    assert_eq!(&output[44..52], b"INFOINAM");
    assert_eq!(&output[56..63], b"source\0");
    assert_eq!(&output[64..68], b"data");
    assert_eq!(&output[72..], &[0, 128, 0, 192, 0, 0, 0, 127]);
    assert_eq!(std::fs::read(&source).unwrap(), input);
    let restored = Storage::open(&database).unwrap().tasks().unwrap().remove(0);
    assert_eq!(restored.id, queued.id);
    assert_eq!(restored.status, Status::Completed);
}

#[tokio::test]
async fn native_flac_roundtrips_pcm_and_tags_without_media_executables() {
    let tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let root = tempfile::tempdir().unwrap();
    let no_tools = Tools::load(root.path().join("no-executables"));
    let (sender, mut cancel) = tokio::sync::watch::channel(false);

    for (bits, channels, rate, expected_md5) in [
        (16u16, 1u16, 44_100u32, "ed0f6b89c7e658078db82bc96ae236ac"),
        (24, 2, 48_000, "bed8a2871bcec3e991db30b2ec77cdbc"),
    ] {
        let work = root.path().join(bits.to_string());
        std::fs::create_dir(&work).unwrap();
        let width = usize::from(bits / 8);
        let alignment = channels * (bits / 8);
        let title = "Essai FLAC été";
        let frames = 4096 * 3 + 23;
        let mut pcm = Vec::new();
        for index in 0..frames {
            for channel in 0..u32::from(channels) {
                let sample = match index / 4096 {
                    0 => 0,
                    1 => index as i32 - 5800 * (channel as i32 + 1),
                    _ => (index ^ channel).wrapping_mul(0x9e37_79b9).rotate_left(17) as i32,
                };
                pcm.extend_from_slice(&sample.to_le_bytes()[..width]);
            }
        }
        // IART and INAM are preserved as Vorbis comments. The output option replaces INAM.
        let info = b"INFOIART\x08\0\0\0Artiste\0INAM\x07\0\0\0Source\0\0";
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        let (fmt_length, encoding) = if bits == 24 {
            (40u32, 0xfffeu16)
        } else {
            (16, 1)
        };
        wav.extend_from_slice(&fmt_length.to_le_bytes());
        wav.extend_from_slice(&encoding.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * u32::from(alignment)).to_le_bytes());
        wav.extend_from_slice(&alignment.to_le_bytes());
        wav.extend_from_slice(&bits.to_le_bytes());
        if bits == 24 {
            wav.extend_from_slice(b"\x16\0\x18\0\x03\0\0\0");
            wav.extend_from_slice(b"\x01\0\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71");
        }
        wav.extend_from_slice(b"LIST");
        wav.extend_from_slice(&(info.len() as u32).to_le_bytes());
        wav.extend_from_slice(info);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        wav.extend_from_slice(&pcm);
        let riff_length = (wav.len() as u32) - 8;
        wav[4..8].copy_from_slice(&riff_length.to_le_bytes());
        let source = work.join("source.wav");
        std::fs::write(&source, &wav).unwrap();
        let request = DownloadRequest {
            url: String::new(),
            title: title.into(),
            kind: "audio".into(),
            format: "flac".into(),
            quality: 0,
            bitrate: 192,
            destination: work.display().to_string(),
            metadata: true,
            tags: None,
        };
        let output = engine::convert_local(&no_tools, &source, &request, &work, &mut cancel)
            .await
            .unwrap();
        let report = engine::validate_output(&no_tools, &output, &request, &mut cancel)
            .await
            .unwrap();
        assert_eq!(report.creator.as_deref(), Some("Artiste"));
        assert_eq!(report.duration, Some(f64::from(frames) / f64::from(rate)));
        let encoded = std::fs::read(&output).unwrap();
        assert!(encoded.len() < pcm.len(), "compressed FLAC");
        let md5 = encoded[26..42]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(md5, expected_md5);

        let raw = work.join("decoded.pcm");
        let raw_format = if bits == 16 { "s16le" } else { "s24le" };
        let args = [
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-err_detect",
            "crccheck+explode",
            "-i",
            &output.display().to_string(),
            "-f",
            raw_format,
            &raw.display().to_string(),
        ]
        .map(String::from);
        process::run(
            &tools.verified("ffmpeg").unwrap(),
            &args,
            None,
            &mut cancel,
            Duration::from_secs(20),
            |_| {},
        )
        .await
        .unwrap();
        assert!(
            std::fs::read(&raw).unwrap() == pcm,
            "PCM {bits} bits must match byte for byte"
        );

        let args = [
            "-v",
            "error",
            "-show_entries",
            "stream=bits_per_raw_sample:format_tags=artist,title",
            "-of",
            "json",
            &output.display().to_string(),
        ]
        .map(String::from);
        let metadata = process::run(
            &tools.verified("ffprobe").unwrap(),
            &args,
            None,
            &mut cancel,
            Duration::from_secs(20),
            |_| {},
        )
        .await
        .unwrap();
        let metadata: serde_json::Value = serde_json::from_str(&metadata).unwrap();
        assert_eq!(
            metadata["streams"][0]["bits_per_raw_sample"],
            bits.to_string()
        );
        assert_eq!(metadata["format"]["tags"]["title"], title);
        assert_eq!(metadata["format"]["tags"]["artist"], "Artiste");
        assert!(std::fs::read(&source).unwrap() == wav);
        let duplicate = engine::convert_local(&no_tools, &source, &request, &work, &mut cancel)
            .await
            .unwrap_err();
        assert_eq!(duplicate.code, "FILE_EXISTS");
        assert!(std::fs::read(&output).unwrap() == encoded);

        let cancelled = work.join("cancelled");
        std::fs::create_dir(&cancelled).unwrap();
        sender.send(true).unwrap();
        let error = engine::convert_local(&no_tools, &source, &request, &cancelled, &mut cancel)
            .await
            .unwrap_err();
        assert_eq!(error.code, "DOWNLOAD_CANCELLED");
        assert!(!cancelled.join("converted.flac").exists());
        sender.send(false).unwrap();
        cancel.borrow_and_update();
    }
}

#[tokio::test]
async fn native_service_extracts_original_audio_and_produces_compatible_mp4() {
    let tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("combined.mkv");
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let args = [
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=size=32x32:duration=0.5",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=0.5",
        "-c:v",
        "mpeg4",
        "-c:a",
        "pcm_s16le",
        &source.display().to_string(),
    ]
    .map(String::from);
    process::run(
        &tools.verified("ffmpeg").unwrap(),
        &args,
        None,
        &mut cancel,
        Duration::from_secs(20),
        |_| {},
    )
    .await
    .unwrap();
    let mut request = DownloadRequest {
        url: "https://vimeo.com/1".into(),
        title: "Essai de pistes".into(),
        kind: "audio".into(),
        format: "original".into(),
        quality: 0,
        bitrate: 192,
        destination: root.path().display().to_string(),
        metadata: false,
        tags: None,
    };
    assert!(
        engine::validate_output(&tools, &source, &request, &mut cancel)
            .await
            .is_err()
    );
    let audio = engine::convert(&tools, &source, &request, root.path(), &mut cancel)
        .await
        .unwrap();
    assert_eq!(audio.extension().unwrap(), "mka");
    engine::validate_output(&tools, &audio, &request, &mut cancel)
        .await
        .unwrap();
    request.kind = "video".into();
    request.format = "mp4".into();
    assert!(
        engine::validate_output(&tools, &source, &request, &mut cancel)
            .await
            .is_err()
    );
    let video = engine::convert(&tools, &source, &request, root.path(), &mut cancel)
        .await
        .unwrap();
    assert_eq!(video.extension().unwrap(), "mp4");
    engine::validate_output(&tools, &video, &request, &mut cancel)
        .await
        .unwrap();

    use audioforge_lib::{
        domain::{OutputOptions, Settings, Status},
        queue::Queue,
        storage::Storage,
    };
    let database = root.path().join("local.sqlite");
    let queue = Queue::new(
        Storage::open(&database).unwrap(),
        tools,
        Settings {
            destination: request.destination.clone(),
            audio_format: "mp3".into(),
            video_format: "mp4".into(),
            mp3_bitrate: 192,
            concurrency: 1,
            metadata: true,
        },
        |_| {},
    )
    .unwrap();
    let original_size = std::fs::metadata(&video).unwrap().len();
    let queued = queue
        .enqueue_local(
            OutputOptions {
                kind: "audio".into(),
                format: "mp3".into(),
                quality: 0,
                bitrate: 192,
                destination: request.destination,
                metadata: true,
            },
            &video,
        )
        .unwrap();
    queue.start();
    let finished = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let task = queue.tasks().unwrap().remove(0);
            if task.status.terminal() {
                break task;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(finished.status, Status::Completed, "{:?}", finished.error);
    assert!(finished.details.duration.is_some());
    assert!(queue.file_sizes(&[queued.id]).unwrap()[&finished.id].unwrap() > 0);
    assert_eq!(std::fs::metadata(&video).unwrap().len(), original_size);
    assert_eq!(
        Storage::open(&database).unwrap().tasks().unwrap()[0].status,
        Status::Completed
    );
}
