//! Internal extractors, one module per site, so that a site whose pages
//! change cannot break the others. Media identities follow the keys used by
//! yt-dlp (`<extractor>:<id>`), which keeps history and duplicate detection.
//!
//! During the migration, a link that no extractor handles returns
//! [`UNSUPPORTED`] and the engine still hands it to yt-dlp.
mod archive;
mod wikimedia;

use crate::{
    domain::{DownloadRequest, Media, MediaFormat},
    engine::{PLAYLIST_MAX_START, PLAYLIST_PAGE_SIZE},
    error::{AppError, Result},
    net::{self, Client, Hosts},
    security,
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::watch;
use url::Url;

pub(crate) const UNSUPPORTED: &str = "EXTRACTOR_UNSUPPORTED";

pub(crate) trait Extractor: Sync {
    /// Recognises a link of this site, without network access.
    fn handles(&self, url: &Url) -> bool;
    /// Media details, or the playlist page starting at `start` (from 1).
    fn analyze(&self, client: &Client, url: &Url, start: u32) -> Result<Media>;
    /// The file that matches the requested kind, format and quality.
    fn stream(&self, client: &Client, url: &Url, request: &DownloadRequest) -> Result<Stream>;
}

const EXTRACTORS: &[&dyn Extractor] = &[&wikimedia::Wikimedia, &archive::Archive];

/// One file to transfer.
pub(crate) struct Stream {
    pub url: Url,
    pub hosts: Hosts,
    pub ext: &'static str,
    pub size: Option<u64>,
}

/// A downloadable file offered by a site.
#[derive(Clone, Debug)]
pub(crate) struct Variant {
    pub id: String,
    pub url: Url,
    pub ext: &'static str,
    pub height: Option<u32>,
    pub audio: bool,
    pub video: bool,
    pub size: Option<u64>,
    /// The file as uploaded, before any transcoding by the site.
    pub original: bool,
}

impl Variant {
    pub fn format(&self) -> MediaFormat {
        MediaFormat {
            audio_codec: None,
            audio_bitrate: None,
            file_size: self.size,
            id: self.id.clone(),
            ext: self.ext.into(),
            height: self.height,
            audio: self.audio,
            video: self.video,
        }
    }

    pub fn stream(&self, hosts: Hosts) -> Stream {
        Stream {
            url: self.url.clone(),
            hosts,
            ext: self.ext,
            size: self.size,
        }
    }
}

/// Containers the rest of the pipeline reads. Others are not offered.
const EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "webm", "mkv", "ogv", "mp3", "m4a", "ogg", "oga", "opus", "flac", "wav",
    "aac", "mka",
];
const AUDIO_ONLY: &[&str] = &["mp3", "m4a", "ogg", "oga", "opus", "flac", "wav", "aac", "mka"];
/// Video files that an « Original » request can keep as they are.
const PUBLISHABLE_VIDEO: &[&str] = &["mp4", "mov", "webm", "mkv"];

/// The known extension of a file name, lowercased.
pub(crate) fn extension(name: &str) -> Option<&'static str> {
    let (_, ext) = name.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    EXTENSIONS.iter().copied().find(|known| *known == ext)
}

pub(crate) fn audio_only(ext: &str) -> bool {
    AUDIO_ONLY.contains(&ext)
}

/// Mirrors `bestaudio/best` and `bestvideo[height<=N]+bestaudio/best[height<=N]`
/// for sites that serve each variant as a single file.
pub(crate) fn choose<'a>(variants: &'a [Variant], request: &DownloadRequest) -> Result<&'a Variant> {
    let chosen = if request.kind == "audio" {
        let audio = variants.iter().filter(|v| v.audio && !v.video);
        audio
            .max_by_key(|v| (v.original, v.size))
            .or_else(|| {
                variants
                    .iter()
                    .filter(|v| v.audio || v.video)
                    .max_by_key(|v| (v.original, v.height, v.size))
            })
    } else {
        variants
            .iter()
            .filter(|v| v.video)
            .filter(|v| request.quality == 0 || v.height.is_some_and(|h| h <= request.quality))
            .max_by_key(|v| {
                (
                    v.ext == request.format,
                    PUBLISHABLE_VIDEO.contains(&v.ext),
                    v.height,
                    v.original,
                    v.size,
                )
            })
    };
    chosen.ok_or_else(|| {
        AppError::new(
            "FORMAT_UNAVAILABLE",
            if request.kind == "audio" {
                "Ce média ne propose aucun fichier audio téléchargeable."
            } else {
                "Ce média ne propose pas de vidéo dans la qualité demandée."
            },
        )
    })
}

/// Splits a playlist into the page that starts at `start`.
pub(crate) fn page<T>(items: Vec<T>, start: u32) -> (Vec<T>, Option<u32>) {
    let skip = start.saturating_sub(1) as usize;
    let total = items.len();
    let next = (total > skip + PLAYLIST_PAGE_SIZE as usize && start < PLAYLIST_MAX_START)
        .then_some(start + PLAYLIST_PAGE_SIZE);
    let items = items
        .into_iter()
        .skip(skip)
        .take(PLAYLIST_PAGE_SIZE as usize)
        .collect();
    (items, next)
}

/// Seconds from `12.5`, `01:02` or `1:02:03.5`.
pub(crate) fn duration(text: &str) -> Option<f64> {
    let mut seconds = 0.0;
    for part in text.trim().split(':') {
        let value: f64 = part.parse().ok()?;
        seconds = seconds * 60.0 + value;
    }
    (seconds.is_finite() && seconds >= 0.0).then_some(seconds)
}

/// Decodes one URL path segment and refuses names that could act as paths.
pub(crate) fn decode_segment(encoded: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut iter = encoded.bytes();
    while let Some(byte) = iter.next() {
        bytes.push(if byte == b'%' {
            let hi = char::from(iter.next()?).to_digit(16)?;
            let lo = char::from(iter.next()?).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            byte
        });
    }
    let text = String::from_utf8(bytes).ok()?;
    (!text.is_empty()
        && text != "."
        && text != ".."
        && text.chars().count() <= 255
        && !text.chars().any(|c| c.is_control() || "/\\".contains(c)))
    .then_some(text)
}

pub(crate) fn unsupported() -> AppError {
    AppError::new(UNSUPPORTED, "Ce lien n’est pas pris en charge par le moteur intégré.")
}

fn find(url: &Url) -> Option<&'static dyn Extractor> {
    EXTRACTORS.iter().copied().find(|e| e.handles(url))
}

/// Media types a server may announce for a file of this extension.
fn accepts(ext: &str, mime: &str) -> bool {
    let mime = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let types: &[&str] = match ext {
        "mp4" | "m4v" => &["video/mp4", "audio/mp4", "video/x-m4v"],
        "mov" => &["video/quicktime", "video/mp4"],
        "webm" => &["video/webm", "audio/webm"],
        "mkv" | "mka" => &["video/x-matroska", "audio/x-matroska", "video/matroska", "audio/matroska"],
        "ogv" | "ogg" | "oga" | "opus" => &["video/ogg", "audio/ogg", "application/ogg", "audio/opus"],
        "mp3" => &["audio/mpeg", "audio/mp3"],
        "m4a" => &["audio/mp4", "audio/m4a", "audio/x-m4a"],
        "flac" => &["audio/flac", "audio/x-flac"],
        "wav" => &["audio/wav", "audio/x-wav", "audio/wave", "audio/vnd.wave"],
        "aac" => &["audio/aac", "audio/aacp", "audio/x-aac"],
        _ => &[],
    };
    // Generic binary types still exclude HTML or JSON error pages.
    types.contains(&mime.as_str()) || mime == "application/octet-stream"
}

pub(crate) async fn analyze(
    url: &Url,
    start: u32,
    cancel: &mut watch::Receiver<bool>,
) -> Result<Media> {
    let extractor = find(url).ok_or_else(unsupported)?;
    let url = url.clone();
    net::run(
        cancel,
        Duration::from_secs(120),
        move |client| extractor.analyze(client, &url, start),
        |_| {},
    )
    .await
}

pub(crate) async fn download(
    url: &Url,
    request: &DownloadRequest,
    work: &Path,
    cancel: &mut watch::Receiver<bool>,
    mut on_line: impl FnMut(&str) + Send,
) -> Result<PathBuf> {
    let extractor = find(url).ok_or_else(unsupported)?;
    let root = std::fs::canonicalize(work)?;
    let (url, request, folder) = (url.clone(), request.clone(), root.clone());
    let path = net::run(
        cancel,
        Duration::from_secs(3600),
        move |client| {
            let stream = extractor.stream(client, &url, &request)?;
            let path = folder.join(format!("source.{}", stream.ext));
            let ext = stream.ext;
            client.save(
                &stream.url,
                stream.hosts,
                &path,
                &|mime| accepts(ext, mime),
                stream.size,
            )?;
            Ok(path)
        },
        |update| {
            on_line(&format!(
                "AF_PROGRESS:{}",
                serde_json::json!({
                    "downloaded_bytes": update.bytes,
                    "total_bytes": update.total,
                    "speed": update.speed,
                    "eta": update.eta,
                })
            ))
        },
    )
    .await?;
    security::safe_child(&root, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variant(id: &str, ext: &'static str, height: Option<u32>, audio: bool, video: bool, original: bool) -> Variant {
        Variant {
            id: id.into(),
            url: Url::parse(&format!("https://archive.org/download/item/{id}.{ext}")).unwrap(),
            ext,
            height,
            audio,
            video,
            size: Some(10),
            original,
        }
    }

    fn request(kind: &str, format: &str, quality: u32) -> DownloadRequest {
        DownloadRequest {
            url: "https://archive.org/details/item".into(),
            title: "Titre".into(),
            kind: kind.into(),
            format: format.into(),
            quality,
            bitrate: 192,
            destination: "C:/A".into(),
            metadata: false,
            tags: None,
        }
    }

    #[test]
    fn selection_follows_kind_container_and_height() {
        let variants = [
            variant("ogv", "ogv", Some(304), true, true, false),
            variant("mp4", "mp4", Some(240), true, true, false),
            variant("hd", "webm", Some(1080), true, true, true),
            variant("flac", "flac", None, true, false, true),
        ];
        assert_eq!(choose(&variants, &request("audio", "mp3", 0)).unwrap().id, "flac");
        assert_eq!(choose(&variants, &request("video", "original", 0)).unwrap().id, "hd");
        assert_eq!(choose(&variants, &request("video", "mp4", 0)).unwrap().id, "mp4");
        assert_eq!(choose(&variants, &request("video", "original", 480)).unwrap().id, "mp4");
        assert_eq!(
            choose(&variants[..2], &request("video", "mkv", 0)).unwrap().id,
            "mp4",
            "a publishable container beats a taller one"
        );
        assert_eq!(choose(&variants[..1], &request("video", "original", 0)).unwrap().id, "ogv");
        assert_eq!(
            choose(&variants, &request("video", "original", 360)).unwrap().id,
            "mp4",
            "a height above the limit is excluded"
        );
        assert_eq!(
            choose(&variants[3..], &request("video", "mp4", 0)).unwrap_err().code,
            "FORMAT_UNAVAILABLE"
        );
        assert_eq!(choose(&variants[..1], &request("audio", "mp3", 0)).unwrap().id, "ogv");
    }

    #[test]
    fn playlist_pages_match_the_engine_pagination() {
        let (items, next) = page((1..=450).collect(), 1);
        assert_eq!((items.len(), items[0], next), (200, 1, Some(201)));
        let (items, next) = page((1..=450).collect(), 401);
        assert_eq!((items, next), ((401..=450).collect(), None));
    }

    #[test]
    fn durations_segments_and_types_are_strict() {
        assert_eq!(duration("59.77"), Some(59.77));
        assert_eq!(duration("1:02:03.5"), Some(3723.5));
        assert_eq!(duration("abc"), None);
        assert_eq!(decode_segment("Un%20%C3%A9t%C3%A9.mp3").as_deref(), Some("Un été.mp3"));
        for bad in ["..", "a%2Fb", "a%5Cb", "a%00b", "%zz", ""] {
            assert_eq!(decode_segment(bad), None, "{bad}");
        }
        assert!(accepts("webm", "video/webm; codecs=vp9"));
        assert!(accepts("mp3", "application/octet-stream"));
        assert!(!accepts("mp3", "text/html; charset=utf-8"));
        assert_eq!(extension("Titre.OGV"), Some("ogv"));
        assert_eq!(extension("film.mpeg"), None);
    }
}
