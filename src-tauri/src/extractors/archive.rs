//! Internet Archive items through the metadata API
//! (<https://archive.org/developers/md-read.html>).
//!
//! As in yt-dlp, each original audio or video file is an entry and its
//! derivatives are its formats. An item with one entry is a media
//! (`archiveorg:<item>`), otherwise a playlist whose entries are
//! `archiveorg:<item>/<file>`. `download/` links keep the identity of the
//! generic extractor, which is the exact link.
use super::{decode_segment, duration, extension, page, unsupported, Extractor, Stream, Variant};
use crate::{
    domain::{DownloadRequest, Media, PlaylistEntry},
    error::{AppError, Result},
    net::{Client, Hosts},
};
use serde_json::Value;
use url::Url;

/// The API and the download servers (`ia800000.us.archive.org`, …).
const HOSTS: Hosts = &["archive.org"];

pub(super) struct Archive;

#[derive(Debug, PartialEq)]
enum Link {
    /// `details/<item>[/<file>]` or `embed/<item>[/<file>]`.
    Item { id: String, file: Option<String> },
    /// `download/<item>/<file>`.
    Download { id: String, file: String },
}

fn link(url: &Url) -> Option<Link> {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !matches!(url.host_str()?, "archive.org" | "www.archive.org")
    {
        return None;
    }
    let mut segments = url.path_segments()?.filter(|s| !s.is_empty());
    let kind = segments.next()?;
    let id = segments.next()?;
    if id.is_empty()
        || id.len() > 100
        || id.starts_with('.')
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return None;
    }
    let file = segments
        .map(decode_segment)
        .collect::<Option<Vec<_>>>()?
        .join("/");
    let id = id.to_owned();
    match kind {
        "details" | "embed" => Some(Link::Item {
            id,
            file: (!file.is_empty()).then_some(file),
        }),
        "download" if !file.is_empty() => Some(Link::Download { id, file }),
        _ => None,
    }
}

/// Builds `https://archive.org/<kind>/<item>/<file>` with each part encoded.
fn address(kind: &str, id: &str, file: Option<&str>) -> Url {
    let mut url = Url::parse("https://archive.org/").expect("URL fixe");
    {
        let mut path = url.path_segments_mut().expect("URL hiérarchique");
        path.clear().push(kind).push(id);
        if let Some(file) = file {
            path.extend(file.split('/'));
        }
    }
    url
}

#[derive(Debug)]
struct Entry {
    name: String,
    title: String,
    creator: Option<String>,
    duration: Option<f64>,
    variants: Vec<Variant>,
}

#[derive(Debug)]
struct Item {
    id: String,
    title: String,
    creator: Option<String>,
    entries: Vec<Entry>,
}

/// A safe file name: relative, without empty, `.` or `..` parts.
fn file_name(value: &Value) -> Option<&str> {
    let name = value.as_str()?;
    (name.len() <= 1024
        && !name.contains(['\\', '\0'])
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != ".." && !part.chars().any(char::is_control)))
    .then_some(name)
}

fn text(value: &Value) -> Option<String> {
    let value = match value {
        Value::Array(items) => items.first()?,
        other => other,
    };
    let text: String = value.as_str()?.chars().filter(|c| !c.is_control()).take(500).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn flag(value: &Value) -> bool {
    value.as_bool() == Some(true) || value.as_str() == Some("true")
}

fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.trim().parse().ok())
}

impl Item {
    fn parse(data: &Value) -> Result<Self> {
        let metadata = &data["metadata"];
        let id = metadata["identifier"]
            .as_str()
            .filter(|_| !flag(&data["is_dark"]))
            .ok_or_else(|| {
                AppError::new("MEDIA_UNAVAILABLE", "Cet élément Archive.org est introuvable.")
            })?
            .to_owned();
        let files = data["files"].as_array().map(Vec::as_slice).unwrap_or_default();
        let mut entries: Vec<Entry> = files
            .iter()
            .filter(|f| f["source"] == "original")
            .filter_map(|f| {
                let name = file_name(&f["name"])?.to_owned();
                Some(Entry {
                    title: text(&f["title"]).unwrap_or_else(|| name.clone()),
                    creator: text(&f["creator"]).or_else(|| text(&f["artist"])),
                    duration: f["length"].as_str().and_then(duration),
                    name,
                    variants: Vec::new(),
                })
            })
            .collect();
        for f in files {
            let Some(name) = file_name(&f["name"]) else { continue };
            let owner = if f["source"] == "original" {
                name
            } else if let Some(original) = f["original"].as_str() {
                original
            } else {
                continue;
            };
            let Some(ext) = extension(name) else { continue };
            if f["format"] == "Thumbnail" || flag(&f["private"]) {
                continue;
            }
            let Some(entry) = entries.iter_mut().find(|e| e.name == owner) else { continue };
            let audio_only = super::audio_only(ext);
            entry.variants.push(Variant {
                id: entry.variants.len().to_string(),
                url: address("download", &id, Some(name)),
                ext,
                height: number(&f["height"]).and_then(|h| u32::try_from(h).ok()).filter(|h| *h > 0),
                audio: true,
                video: !audio_only,
                size: number(&f["size"]).filter(|size| *size > 0),
                original: f["source"] == "original",
            });
        }
        entries.retain(|entry| !entry.variants.is_empty());
        Ok(Self {
            title: text(&metadata["title"]).unwrap_or_else(|| id.clone()),
            creator: text(&metadata["creator"]),
            id,
            entries,
        })
    }

    /// The entry of a file, whether it is the original or one of its derivatives.
    fn entry(&self, file: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| {
            entry.name == file || entry.variants.iter().any(|v| v.url == address("download", &self.id, Some(file)))
        })
    }

    fn media(self, source: &str, file: Option<&str>, start: u32) -> Result<Media> {
        let none = || {
            AppError::new(
                "INVALID_MEDIA",
                "Cet élément Archive.org ne contient aucun fichier audio ou vidéo accessible.",
            )
        };
        if let Some(file) = file {
            let entry = self.entry(file).ok_or_else(none)?;
            let id = format!("{}/{}", self.id, entry.name);
            return Ok(Media {
                media_key: Some(format!("archiveorg:{id}")),
                id,
                url: source.into(),
                title: entry.title.clone(),
                creator: entry.creator.clone().or_else(|| self.creator.clone()),
                duration: entry.duration,
                music: Default::default(),
                formats: entry.variants.iter().map(Variant::format).collect(),
                entries: Vec::new(),
                is_playlist: false,
                next_start: None,
            });
        }
        if let [entry] = self.entries.as_slice() {
            return Ok(Media {
                media_key: Some(format!("archiveorg:{}", self.id)),
                url: source.into(),
                creator: self.creator.or_else(|| entry.creator.clone()),
                duration: entry.duration,
                music: Default::default(),
                formats: entry.variants.iter().map(Variant::format).collect(),
                entries: Vec::new(),
                is_playlist: false,
                next_start: None,
                id: self.id,
                title: self.title,
            });
        }
        if self.entries.is_empty() {
            return Err(none());
        }
        let entries = self
            .entries
            .iter()
            .map(|entry| PlaylistEntry {
                id: format!("{}/{}", self.id, entry.name),
                url: address("details", &self.id, Some(&entry.name)).into(),
                title: entry.title.clone(),
                duration: entry.duration,
                creator: entry.creator.clone(),
                media_key: Some(format!("archiveorg:{}/{}", self.id, entry.name)),
            })
            .collect();
        let (entries, next_start) = page(entries, start);
        Ok(Media {
            url: source.into(),
            creator: self.creator,
            duration: None,
            music: Default::default(),
            formats: Vec::new(),
            entries,
            is_playlist: true,
            media_key: None,
            next_start,
            id: self.id,
            title: self.title,
        })
    }
}

fn metadata(client: &Client, id: &str) -> Result<Item> {
    Item::parse(&client.json(&address("metadata", id, None), HOSTS)?)
}

impl Extractor for Archive {
    fn handles(&self, url: &Url) -> bool {
        link(url).is_some()
    }

    fn analyze(&self, client: &Client, url: &Url, start: u32) -> Result<Media> {
        match link(url).ok_or_else(unsupported)? {
            Link::Item { id, file } => metadata(client, &id)?.media(url.as_str(), file.as_deref(), start),
            Link::Download { id, file } => {
                let item = metadata(client, &id)?;
                let wanted = address("download", &item.id, Some(&file));
                let variant = item
                    .entries
                    .iter()
                    .flat_map(|e| &e.variants)
                    .find(|v| v.url == wanted)
                    .ok_or_else(|| AppError::new("INVALID_MEDIA", "Ce fichier Archive.org n’est pas un fichier audio ou vidéo accessible."))?;
                let stem = file.rsplit('/').next().unwrap_or(&file);
                let stem = stem.rsplit_once('.').map_or(stem, |(stem, _)| stem);
                Ok(Media {
                    id: stem.into(),
                    url: url.as_str().into(),
                    title: stem.into(),
                    creator: None,
                    duration: None,
                    music: Default::default(),
                    formats: vec![variant.format()],
                    entries: Vec::new(),
                    is_playlist: false,
                    media_key: None,
                    next_start: None,
                })
            }
        }
    }

    fn stream(&self, client: &Client, url: &Url, request: &DownloadRequest) -> Result<Stream> {
        let (id, file) = match link(url).ok_or_else(unsupported)? {
            Link::Item { id, file } => (id, file),
            Link::Download { id, file } => {
                let item = metadata(client, &id)?;
                let wanted = address("download", &item.id, Some(&file));
                return item
                    .entries
                    .iter()
                    .flat_map(|e| &e.variants)
                    .find(|v| v.url == wanted)
                    .map(|v| v.stream(HOSTS))
                    .ok_or_else(|| AppError::new("INVALID_MEDIA", "Ce fichier Archive.org n’est pas un fichier audio ou vidéo accessible."));
            }
        };
        let item = metadata(client, &id)?;
        let entry = match file.as_deref() {
            Some(file) => item.entry(file),
            None => match item.entries.as_slice() {
                [entry] => Some(entry),
                [] => None,
                _ => {
                    return Err(AppError::new(
                        "INVALID_SETTINGS",
                        "Ce lien est une playlist. Choisissez ses éléments après l’analyse.",
                    ))
                }
            },
        }
        .ok_or_else(|| AppError::new("INVALID_MEDIA", "Cet élément Archive.org ne contient aucun fichier audio ou vidéo accessible."))?;
        Ok(super::choose(&entry.variants, request)?.stream(HOSTS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_cover_details_embed_and_download_only() {
        let parse = |url: &str| link(&Url::parse(url).unwrap());
        assert_eq!(
            parse("https://archive.org/details/Popeye_forPresident?autoplay=1"),
            Some(Link::Item { id: "Popeye_forPresident".into(), file: None })
        );
        assert_eq!(
            parse("https://www.archive.org/embed/Election_Ads/Disque%201/01%20%C3%A9t%C3%A9.mp3"),
            Some(Link::Item { id: "Election_Ads".into(), file: Some("Disque 1/01 été.mp3".into()) })
        );
        assert_eq!(
            parse("https://archive.org/download/item/a.mp3"),
            Some(Link::Download { id: "item".into(), file: "a.mp3".into() })
        );
        for url in [
            "http://archive.org/details/item",
            "https://archive.org.evil.test/details/item",
            "https://ia800.us.archive.org/details/item",
            "https://archive.org/search?query=x",
            "https://archive.org/details/.hidden",
            "https://archive.org/details/a%2Fb",
            "https://archive.org/details/item/a%2F..%2Fb",
            "https://archive.org/download/item",
        ] {
            assert_eq!(parse(url), None, "{url}");
        }
        assert_eq!(
            address("details", "item", Some("Disque 1/01 été #1.mp3")).as_str(),
            "https://archive.org/details/item/Disque%201/01%20%C3%A9t%C3%A9%20%231.mp3"
        );
    }

    /// Reduced shape of the metadata recorded for two public-domain items.
    fn popeye() -> Value {
        serde_json::json!({
            "metadata": {"identifier": "Popeye_forPresident", "title": "Popeye for President", "creator": "Paramount Pictures"},
            "files": [
                {"name": "Popeye_forPresident.gif", "source": "derivative", "original": "Popeye_forPresident.mpeg", "format": "Animated GIF"},
                {"name": "Popeye_forPresident.mpeg", "source": "original", "format": "MPEG2", "title": "Popeye for President", "size": "179044352", "length": "370.20"},
                {"name": "Popeye_forPresident.ogv", "source": "derivative", "format": "Ogg Video", "original": "Popeye_forPresident.mpeg", "size": "26138707", "height": "304"},
                {"name": "Popeye_forPresident.thumbs/Popeye_forPresident_000001.jpg", "source": "derivative", "format": "Thumbnail", "original": "Popeye_forPresident.mpeg"},
                {"name": "Popeye_forPresident_512kb.mp4", "source": "derivative", "format": "512Kb MPEG4", "original": "Popeye_forPresident.mpeg", "size": "26989036", "height": "240"},
                {"name": "Popeye_forPresident_meta.xml", "source": "metadata", "format": "Metadata"},
                {"name": "__ia_thumb.jpg", "source": "original", "format": "Item Tile"}
            ]
        })
    }

    fn election() -> Value {
        let mut files = Vec::new();
        for name in ["Jingle", "Ike", "Jackie"] {
            files.push(serde_json::json!({"name": format!("{name}.mpg"), "source": "original", "length": "59.77", "size": "100", "height": "240"}));
            files.push(serde_json::json!({"name": format!("{name}.mp4"), "source": "derivative", "original": format!("{name}.mpg"), "size": "50", "height": "240"}));
        }
        files.push(serde_json::json!({"name": "private.mp4", "source": "original", "private": "true"}));
        serde_json::json!({"metadata": {"identifier": "Election_Ads", "title": "Election Commercials", "creator": ["A", "B"]}, "files": files})
    }

    #[test]
    fn single_entry_items_keep_the_yt_dlp_identity() {
        let media = Item::parse(&popeye()).unwrap().media("https://archive.org/details/Popeye_forPresident", None, 1).unwrap();
        assert_eq!(media.media_key.as_deref(), Some("archiveorg:Popeye_forPresident"));
        assert_eq!(media.title, "Popeye for President");
        assert_eq!(media.creator.as_deref(), Some("Paramount Pictures"));
        assert_eq!(media.duration, Some(370.2));
        let formats: Vec<_> = media.formats.iter().map(|f| (f.id.as_str(), f.ext.as_str(), f.height)).collect();
        assert_eq!(formats, [("0", "ogv", Some(304)), ("1", "mp4", Some(240))]);
    }

    #[test]
    fn multi_file_items_are_playlists_with_one_link_per_entry() {
        let media = Item::parse(&election()).unwrap().media("https://archive.org/details/Election_Ads", None, 1).unwrap();
        assert!(media.is_playlist);
        assert_eq!(media.creator.as_deref(), Some("A"));
        let entries: Vec<_> = media.entries.iter().map(|e| (e.url.as_str(), e.media_key.as_deref().unwrap())).collect();
        assert_eq!(
            entries,
            [
                ("https://archive.org/details/Election_Ads/Jingle.mpg", "archiveorg:Election_Ads/Jingle.mpg"),
                ("https://archive.org/details/Election_Ads/Ike.mpg", "archiveorg:Election_Ads/Ike.mpg"),
                ("https://archive.org/details/Election_Ads/Jackie.mpg", "archiveorg:Election_Ads/Jackie.mpg"),
            ]
        );
        let entry = Item::parse(&election()).unwrap().media(entries[1].0, Some("Ike.mp4"), 1).unwrap();
        assert_eq!(entry.media_key.as_deref(), Some("archiveorg:Election_Ads/Ike.mpg"));
        assert_eq!(entry.title, "Ike.mpg");
        assert_eq!(entry.formats.len(), 1, "an .mpg original is not offered");
    }

    #[test]
    fn missing_and_empty_items_are_refused_in_french() {
        assert_eq!(Item::parse(&serde_json::json!({})).unwrap_err().code, "MEDIA_UNAVAILABLE");
        let mut dark = popeye();
        dark["is_dark"] = true.into();
        assert_eq!(Item::parse(&dark).unwrap_err().code, "MEDIA_UNAVAILABLE");
        let empty = serde_json::json!({"metadata": {"identifier": "x"}, "files": [{"name": "a.pdf", "source": "original"}]});
        assert_eq!(Item::parse(&empty).unwrap().media("https://archive.org/details/x", None, 1).unwrap_err().code, "INVALID_MEDIA");
    }
}
