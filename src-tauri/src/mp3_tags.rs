//! Title, artist and front cover of exported MP3 files.
//!
//! The converted MP3 is copied once more by FFmpeg, without re-encoding, with
//! only the chosen ID3v2.3 frames: TIT2, TPE1 when an artist is known, and an
//! APIC "Cover (front)" picture. A cover that cannot be obtained never blocks
//! the export: the file is written without it and the task keeps a warning.
use crate::{
    domain::{thumbnail_url, Cover, TrackTags, COVER_EXTENSIONS},
    error::{AppError, Result},
    process, security,
    tools::Tools,
};
use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::watch;

/// Largest source image accepted, remote or local.
pub const IMAGE_LIMIT: usize = 10 * 1024 * 1024;
/// Longest side of the embedded JPEG; Android players scale it down anyway.
const COVER_SIDE: u32 = 1200;
const IMAGE_DEMUXERS: &str = "image2,jpeg_pipe,png_pipe,webp_pipe";

/// Image types recognised from their first bytes, never from a file name.
pub fn image_type(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("image/jpeg", "jpg"))
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("image/png", "png"))
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("image/webp", "webp"))
    } else {
        None
    }
}

fn unreadable() -> AppError {
    AppError::new(
        "INVALID_MEDIA",
        "L’image n’est pas un fichier JPEG, PNG ou WebP lisible.",
    )
}

/// Preview shown before queueing, as a `data:` address allowed by the CSP.
pub fn data_url(bytes: &[u8]) -> Result<String> {
    let (mime, _) = image_type(bytes).ok_or_else(unreadable)?;
    Ok(format!("data:{mime};base64,{}", base64(bytes)))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                TABLE[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// Reads a local image chosen in the native dialog.
pub fn read_local(path: &Path) -> Result<(PathBuf, Vec<u8>)> {
    let path = security::local_file(path, COVER_EXTENSIONS)?;
    let mut bytes = Vec::new();
    std::fs::File::open(&path)?.take((IMAGE_LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > IMAGE_LIMIT {
        return Err(AppError::new(
            "INVALID_MEDIA",
            "L’image dépasse 10 Mio. Choisissez une image plus légère.",
        ));
    }
    image_type(&bytes).ok_or_else(unreadable)?;
    Ok((path, bytes))
}

/// Downloads a video thumbnail through the public-address broker.
#[cfg(windows)]
pub async fn fetch_thumbnail(url: &str, cancel: &mut watch::Receiver<bool>) -> Result<Vec<u8>> {
    let url = thumbnail_url(url)?;
    let bytes = crate::net::run(
        cancel,
        Duration::from_secs(30),
        move |client| client.image(&url, crate::domain::THUMBNAIL_HOSTS, IMAGE_LIMIT),
        |_| {},
    )
    .await?;
    image_type(&bytes).ok_or_else(unreadable)?;
    Ok(bytes)
}
#[cfg(not(windows))]
pub async fn fetch_thumbnail(url: &str, _: &mut watch::Receiver<bool>) -> Result<Vec<u8>> {
    thumbnail_url(url)?;
    Err(AppError::new(
        "UNSUPPORTED_URL",
        "La miniature n’est téléchargeable que sous Windows.",
    ))
}

async fn ffmpeg(
    tools: &Tools,
    args: Vec<String>,
    work: &Path,
    output: &Path,
    cancel: &mut watch::Receiver<bool>,
) -> Result<()> {
    if output.exists() {
        return Err(AppError::new(
            "FILE_EXISTS",
            "Le fichier de travail existe déjà. Il ne sera pas écrasé.",
        ));
    }
    let mut full: Vec<String> = [
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-n",
        "-protocol_whitelist",
        "file,pipe",
    ]
    .map(String::from)
    .to_vec();
    full.extend(args);
    full.push(output.display().to_string());
    process::run(
        &tools.verified("ffmpeg")?,
        &full,
        Some(work),
        cancel,
        Duration::from_secs(600),
        |_| {},
    )
    .await?;
    if !std::fs::metadata(output).is_ok_and(|m| m.is_file() && m.len() > 0) {
        return Err(AppError::new(
            "FFMPEG_ERROR",
            "FFmpeg n’a produit aucun fichier valide.",
        ));
    }
    Ok(())
}

/// Source image of the cover, copied into the work folder.
async fn cover_source(
    cover: &Cover,
    work: &Path,
    cancel: &mut watch::Receiver<bool>,
) -> Result<PathBuf> {
    let bytes = match cover {
        Cover::Thumbnail { url } => fetch_thumbnail(url, cancel).await?,
        Cover::Local { path } => {
            read_local(Path::new(path))
                .map_err(|_| {
                    AppError::new(
                        "INVALID_PATH",
                        "L’image locale choisie est introuvable ou illisible.",
                    )
                })?
                .1
        }
    };
    let (_, ext) = image_type(&bytes).ok_or_else(unreadable)?;
    let path = work.join(format!("cover-source.{ext}"));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| std::io::Write::write_all(&mut file, &bytes))?;
    Ok(path)
}

/// Baseline JPEG in full-range 4:2:0, which every Android tag reader decodes.
async fn android_jpeg(
    tools: &Tools,
    source: &Path,
    work: &Path,
    cancel: &mut watch::Receiver<bool>,
) -> Result<PathBuf> {
    let output = work.join("cover.jpg");
    let scale = format!(
        "scale='min({COVER_SIDE},iw)':'min({COVER_SIDE},ih)':force_original_aspect_ratio=decrease,format=yuvj420p"
    );
    let args = [
        "-format_whitelist",
        IMAGE_DEMUXERS,
        "-i",
        &source.display().to_string(),
        "-map",
        "0:v:0",
        "-frames:v",
        "1",
        "-vf",
        &scale,
        "-c:v",
        "mjpeg",
        "-q:v",
        "3",
        "-update",
        "1",
        "-map_metadata",
        "-1",
    ]
    .map(String::from)
    .to_vec();
    ffmpeg(tools, args, work, &output, cancel).await?;
    Ok(output)
}

/// FFmpeg arguments writing only the chosen ID3v2.3 frames.
pub fn tag_args(input: &Path, tags: &TrackTags, cover: Option<&Path>) -> Vec<String> {
    let mut args = vec!["-i".into(), input.display().to_string()];
    if let Some(cover) = cover {
        args.extend(["-i".into(), cover.display().to_string()]);
    }
    args.extend(["-map".into(), "0:a:0".into()]);
    if cover.is_some() {
        args.extend(["-map".into(), "1:v:0".into()]);
    }
    args.extend(
        [
            "-c",
            "copy",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-id3v2_version",
            "3",
            "-write_id3v1",
            "0",
            "-fflags",
            "+bitexact",
        ]
        .map(String::from),
    );
    args.extend(["-metadata".into(), format!("title={}", tags.title)]);
    if let Some(artist) = &tags.artist {
        args.extend(["-metadata".into(), format!("artist={artist}")]);
    }
    if cover.is_some() {
        args.extend(
            [
                "-disposition:v:0",
                "attached_pic",
                "-metadata:s:v:0",
                "title=Album cover",
                // FFmpeg maps this comment to APIC picture type 3.
                "-metadata:s:v:0",
                "comment=Cover (front)",
            ]
            .map(String::from),
        );
    }
    args.extend(["-f".into(), "mp3".into()]);
    args
}

fn cover_warning(error: &AppError) -> String {
    format!(
        "MP3 enregistré sans pochette : {}",
        error.message.trim_end_matches('.')
    ) + "."
}

/// Writes the tags into a new copy of `input`. Returns it with a warning
/// when the cover had to be left out.
pub async fn apply(
    tools: &Tools,
    input: &Path,
    tags: &TrackTags,
    work: &Path,
    cancel: &mut watch::Receiver<bool>,
) -> Result<(PathBuf, Option<String>)> {
    let text = TrackTags {
        cover: None,
        ..tags.clone()
    }
    .checked()?;
    let mut warning = None;
    let mut cover = None;
    if let Some(choice) = &tags.cover {
        let prepared = match cover_source(choice, work, cancel).await {
            Ok(source) => android_jpeg(tools, &source, work, cancel).await,
            Err(error) => Err(error),
        };
        match prepared {
            Ok(path) => cover = Some(path),
            Err(error) if error.code == "DOWNLOAD_CANCELLED" => return Err(error),
            Err(error) => warning = Some(cover_warning(&error)),
        }
    }
    let output = work.join("tagged.mp3");
    ffmpeg(
        tools,
        tag_args(input, &text, cover.as_deref()),
        work,
        &output,
        cancel,
    )
    .await?;
    Ok((output, warning))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64_matches_rfc_4648_vectors() {
        for (input, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), expected);
        }
    }
    #[test]
    fn images_are_recognised_by_content() {
        assert_eq!(image_type(&[0xFF, 0xD8, 0xFF, 0xE0]).unwrap().1, "jpg");
        assert_eq!(image_type(b"\x89PNG\r\n\x1a\n....").unwrap().1, "png");
        assert_eq!(image_type(b"RIFF\0\0\0\0WEBPVP8 ").unwrap().1, "webp");
        assert!(image_type(b"<svg></svg>").is_none());
        assert!(data_url(b"GIF89a").is_err());
    }
    #[test]
    fn tag_args_write_only_known_frames() {
        let tags = TrackTags {
            title: "BOSS".into(),
            artist: None,
            cover: None,
        };
        let args = tag_args(Path::new("converted.mp3"), &tags, None);
        assert!(args.windows(2).any(|w| w == ["-id3v2_version", "3"]));
        assert!(args.windows(2).any(|w| w == ["-metadata", "title=BOSS"]));
        assert!(!args.iter().any(|a| a.starts_with("artist=")));
        assert!(!args.iter().any(|a| a == "attached_pic"));
        let tags = TrackTags {
            artist: Some("Artiste".into()),
            ..tags
        };
        let args = tag_args(
            Path::new("converted.mp3"),
            &tags,
            Some(Path::new("cover.jpg")),
        );
        assert!(args
            .windows(2)
            .any(|w| w == ["-metadata", "artist=Artiste"]));
        assert!(args.windows(2).any(|w| w == ["-map", "1:v:0"]));
        assert!(args.iter().any(|a| a == "comment=Cover (front)"));
    }
}
