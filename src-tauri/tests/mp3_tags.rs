#![cfg(feature = "native-media-tests")]
//! Real FFmpeg run on the locked binaries; the result is read back byte by
//! byte as an Android tag reader would.
use audioforge_lib::{
    domain::{Cover, TrackTags},
    mp3_tags, process,
    tools::Tools,
};
use std::{collections::HashMap, path::Path, path::PathBuf, time::Duration};

fn tools() -> Tools {
    Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"))
}

async fn ffmpeg(args: &[&str]) {
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let mut full = vec!["-nostdin", "-hide_banner", "-loglevel", "error", "-n"];
    full.extend(args);
    let full: Vec<String> = full.into_iter().map(String::from).collect();
    process::run(
        &tools().verified("ffmpeg").unwrap(),
        &full,
        None,
        &mut cancel,
        Duration::from_secs(30),
        |_| {},
    )
    .await
    .unwrap();
}

/// ID3v2 major version and frames by identifier (v2.3 sizes are plain).
fn id3(path: &Path) -> (u8, HashMap<String, Vec<u8>>) {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[..3], b"ID3", "pas d’en-tête ID3v2");
    let size = bytes[6..10]
        .iter()
        .fold(0usize, |n, b| n << 7 | usize::from(*b & 0x7f));
    let mut frames = HashMap::new();
    let mut at = 10;
    while at + 10 <= 10 + size && bytes[at] != 0 {
        let id = String::from_utf8(bytes[at..at + 4].to_vec()).unwrap();
        let len = u32::from_be_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        frames.insert(id, bytes[at + 10..at + 10 + len].to_vec());
        at += 10 + len;
    }
    (bytes[3], frames)
}

/// TIT2/TPE1 body: encoding byte then UTF-16 with BOM or Latin-1.
fn text(frame: &[u8]) -> String {
    match frame[0] {
        0 => frame[1..].iter().map(|b| *b as char).collect::<String>(),
        1 => {
            let units: Vec<u16> = frame[3..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        }
        other => panic!("encodage {other} inattendu en ID3v2.3"),
    }
    .trim_end_matches('\0')
    .to_owned()
}

/// APIC: encoding, MIME, picture type, description, data.
fn picture(frame: &[u8]) -> (String, u8, &[u8]) {
    let mime_end = 1 + frame[1..].iter().position(|b| *b == 0).unwrap();
    let mime = String::from_utf8(frame[1..mime_end].to_vec()).unwrap();
    let kind = frame[mime_end + 1];
    let rest = &frame[mime_end + 2..];
    let data = if frame[0] == 1 {
        let end = rest.chunks_exact(2).position(|c| c == [0, 0]).unwrap();
        &rest[end * 2 + 2..]
    } else {
        &rest[rest.iter().position(|b| *b == 0).unwrap() + 1..]
    };
    (mime, kind, data)
}

async fn source(root: &Path) -> PathBuf {
    let mp3 = root.join("converted.mp3");
    let path = mp3.display().to_string();
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=1",
        "-c:a",
        "libmp3lame",
        "-metadata",
        "title=ancien titre",
        &path,
    ])
    .await;
    mp3
}

#[tokio::test]
async fn mp3_receives_title_artist_and_android_front_cover() {
    let root = tempfile::tempdir().unwrap();
    let input = source(root.path()).await;
    // WebP like most YouTube thumbnails, converted to JPEG for Android.
    let image = root.path().join("miniature.webp");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=red:s=1280x720",
        "-frames:v",
        "1",
        &image.display().to_string(),
    ])
    .await;
    let work = root.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let tags = TrackTags {
        title: "Titre accentué".into(),
        artist: Some("Artiste Éxemple".into()),
        cover: Some(Cover::Local {
            path: image.display().to_string(),
        }),
    };
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let (output, warning) = mp3_tags::apply(&tools(), &input, &tags, &work, &mut cancel)
        .await
        .unwrap();
    assert_eq!(warning, None);
    let (version, frames) = id3(&output);
    assert_eq!(version, 3);
    assert_eq!(text(&frames["TIT2"]), "Titre accentué");
    assert_eq!(text(&frames["TPE1"]), "Artiste Éxemple");
    let (mime, kind, data) = picture(&frames["APIC"]);
    assert_eq!(mime, "image/jpeg");
    assert_eq!(kind, 3, "type APIC « Front cover »");
    assert!(data.starts_with(&[0xFF, 0xD8, 0xFF]));
    let mut ids: Vec<_> = frames.keys().cloned().collect();
    ids.sort();
    assert_eq!(ids, ["APIC", "TIT2", "TPE1"], "aucune autre trame ID3");
}

#[tokio::test]
async fn boss_without_credit_keeps_only_its_title_and_warns_for_a_missing_cover() {
    let root = tempfile::tempdir().unwrap();
    let input = source(root.path()).await;
    let work = root.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let tags = TrackTags {
        title: "BOSS".into(),
        artist: Some("  ".into()),
        cover: Some(Cover::Local {
            path: root.path().join("disparue.jpg").display().to_string(),
        }),
    };
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let (output, warning) = mp3_tags::apply(&tools(), &input, &tags, &work, &mut cancel)
        .await
        .unwrap();
    assert!(warning.unwrap().starts_with("MP3 enregistré sans pochette"));
    let (version, frames) = id3(&output);
    assert_eq!(version, 3);
    assert_eq!(text(&frames["TIT2"]), "BOSS");
    assert!(!frames.contains_key("TPE1"));
    assert!(!frames.contains_key("APIC"));
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "demande une miniature YouTube inexistante"]
async fn network_unavailable_thumbnail_still_exports() {
    let root = tempfile::tempdir().unwrap();
    let input = source(root.path()).await;
    let work = root.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let tags = TrackTags {
        title: "Sans miniature".into(),
        artist: None,
        cover: Some(Cover::Thumbnail {
            url: "https://i.ytimg.com/vi/AudioForge00/maxresdefault.jpg".into(),
        }),
    };
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let (output, warning) = mp3_tags::apply(&tools(), &input, &tags, &work, &mut cancel)
        .await
        .unwrap();
    assert!(warning.is_some());
    assert!(!id3(&output).1.contains_key("APIC"));
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "télécharge la miniature publique d’une vidéo YouTube"]
async fn network_youtube_thumbnail_becomes_the_front_cover() {
    let root = tempfile::tempdir().unwrap();
    let input = source(root.path()).await;
    let work = root.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let tags = TrackTags {
        title: "Me at the zoo".into(),
        artist: None,
        cover: Some(Cover::Thumbnail {
            url: "https://i.ytimg.com/vi/jNQXAC9IVRw/hqdefault.jpg".into(),
        }),
    };
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let (output, warning) = mp3_tags::apply(&tools(), &input, &tags, &work, &mut cancel)
        .await
        .unwrap();
    assert_eq!(warning, None);
    assert_eq!(picture(&id3(&output).1["APIC"]).1, 3);
}

/// Real chain: yt-dlp analysis and download, FFmpeg MP3, then ID3 tags.
#[tokio::test]
#[cfg(windows)]
#[ignore = "analyse et télécharge une courte vidéo publique YouTube"]
async fn network_youtube_channel_without_credit_reaches_a_tagged_mp3() {
    use audioforge_lib::{domain::DownloadRequest, engine};
    let tools = tools();
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let url = "https://www.youtube.com/watch?v=jNQXAC9IVRw";
    let media = engine::analyze(&tools, url, 1, &mut cancel).await.unwrap();
    assert_eq!(media.music.artist, None, "aucun crédit musical");
    assert!(media.music.channel.is_some());
    let thumbnail = media.music.thumbnail.clone().expect("miniature fournie");
    let root = tempfile::tempdir().unwrap();
    let request = DownloadRequest {
        url: url.into(),
        title: media.title.clone(),
        kind: "audio".into(),
        format: "mp3".into(),
        quality: 0,
        bitrate: 192,
        destination: root.path().display().to_string(),
        metadata: true,
        tags: Some(TrackTags {
            title: media.title.clone(),
            artist: media.music.channel.clone(),
            cover: Some(Cover::Thumbnail { url: thumbnail }),
        }),
    };
    let downloaded = engine::download(&tools, &request, root.path(), &mut cancel, |_| {})
        .await
        .unwrap();
    let converted = engine::convert(&tools, &downloaded, &request, root.path(), &mut cancel)
        .await
        .unwrap();
    let (output, warning) = mp3_tags::apply(
        &tools,
        &converted,
        request.tags.as_ref().unwrap(),
        root.path(),
        &mut cancel,
    )
    .await
    .unwrap();
    assert_eq!(warning, None);
    engine::validate_output(&tools, &output, &request, &mut cancel)
        .await
        .unwrap();
    let (version, frames) = id3(&output);
    assert_eq!(version, 3);
    assert_eq!(text(&frames["TIT2"]), media.title);
    assert_eq!(picture(&frames["APIC"]).1, 3);
    let keep = std::env::temp_dir().join("audioforge-youtube-tagged.mp3");
    let _ = std::fs::remove_file(&keep);
    std::fs::copy(&output, &keep).unwrap();
    println!("AF_KEPT {}", keep.display());
}
