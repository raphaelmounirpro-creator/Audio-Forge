//! Public music metadata. Catalogue URLs can never enter the download queue.
use crate::{
    error::{AppError, Result},
    security,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::watch;

pub(crate) const MAX_TRACKS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Provider {
    Spotify,
    Deezer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Track,
    Album,
    Playlist,
}

impl Kind {
    fn path(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Playlist => "playlist",
        }
    }
}

struct Link {
    provider: Provider,
    kind: Kind,
    id: String,
}

impl Link {
    fn parse(input: &str) -> Result<Self> {
        let url = security::parse_public_https(input)?;
        let provider = match url.host_str() {
            Some("open.spotify.com") => Provider::Spotify,
            Some("www.deezer.com" | "deezer.com") => Provider::Deezer,
            _ => return Err(invalid_link()),
        };
        let segments: Vec<_> = url
            .path()
            .trim_end_matches('/')
            .split('/')
            .skip(1)
            .collect();
        let locale = |part: &str| {
            let code = part.strip_prefix("intl-").unwrap_or(part);
            code.len() == 2 && code.bytes().all(|ch| ch.is_ascii_lowercase())
        };
        let (kind, id) = match segments.as_slice() {
            [kind, id] => (*kind, *id),
            [prefix, kind, id]
                if locale(prefix) || (*prefix == "embed" && provider == Provider::Spotify) =>
            {
                (*kind, *id)
            }
            _ => return Err(invalid_link()),
        };
        let kind = match kind {
            "track" => Kind::Track,
            "album" => Kind::Album,
            "playlist" => Kind::Playlist,
            _ => return Err(invalid_link()),
        };
        let valid = match provider {
            Provider::Spotify => spotify_id(id),
            Provider::Deezer => {
                id.bytes().all(|ch| ch.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|id| id > 0)
            }
        };
        if !valid {
            return Err(invalid_link());
        }
        Ok(Self {
            provider,
            kind,
            id: id.into(),
        })
    }

    fn public_url(&self) -> String {
        let host = match self.provider {
            Provider::Spotify => "open.spotify.com",
            Provider::Deezer => "www.deezer.com",
        };
        format!("https://{host}/{}/{}", self.kind.path(), self.id)
    }
}

fn invalid_link() -> AppError {
    AppError::new(
        "INVALID_CATALOG",
        "Utilisez le lien complet d’un titre, album ou d’une playlist publique Spotify ou Deezer.",
    )
}

fn unavailable() -> AppError {
    AppError::new(
        "CATALOG_UNAVAILABLE",
        "Ce catalogue est indisponible ou ne renvoie aucun titre public lisible.",
    )
}

fn spotify_id(id: &str) -> bool {
    id.len() == 22 && id.bytes().all(|ch| ch.is_ascii_alphanumeric())
}

pub(crate) fn is_catalog_link(input: &str) -> bool {
    Link::parse(input).is_ok()
}
pub(crate) fn track_identity(input: &str) -> Option<String> {
    let link = Link::parse(input).ok()?;
    (link.kind == Kind::Track).then(|| link.public_url())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub title: String,
    pub url: String,
    pub tracks: Vec<CatalogTrack>,
    pub partial: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_tracks: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogTrack {
    pub title: String,
    pub artist: Option<String>,
    pub duration: Option<f64>,
    pub url: String,
}

pub async fn import(input: &str, cancel: &mut watch::Receiver<bool>) -> Result<Catalog> {
    let link = Link::parse(input)?;
    #[cfg(windows)]
    {
        use crate::net;
        use std::time::Duration;
        use url::Url;

        net::run(
            cancel,
            Duration::from_secs(120),
            move |client| {
                let path = format!("{}/{}", link.kind.path(), link.id);
                match link.provider {
                    Provider::Spotify => {
                        let endpoint =
                            Url::parse(&format!("https://open.spotify.com/embed/{path}"))
                                .map_err(AppError::internal)?;
                        let bytes = client.read(
                            &endpoint,
                            &["open.spotify.com"],
                            "text/html",
                            2 * 1024 * 1024,
                        )?;
                        let text = std::str::from_utf8(&bytes).map_err(|_| unavailable())?;
                        let mut catalog = spotify_catalog(&link, text)?;
                        if link.kind == Kind::Playlist {
                            let page = Url::parse(&link.public_url()).map_err(AppError::internal)?;
                            let count = client
                                .read(&page, &["open.spotify.com"], "text/html", 2 * 1024 * 1024)
                                .ok()
                                .and_then(|bytes| spotify_playlist_count(&link, &bytes));
                            client.check_cancel()?;
                            catalog.partial |= count.map_or(catalog.tracks.len() >= 100, |total| {
                                total != catalog.tracks.len()
                            });
                            catalog.total_tracks = count.filter(|total| *total >= catalog.tracks.len());
                        }
                        Ok(catalog)
                    }
                    Provider::Deezer => {
                        let endpoint = Url::parse(&format!("https://api.deezer.com/{path}"))
                            .map_err(AppError::internal)?;
                        let data = client.json(&endpoint, &["api.deezer.com"])?;
                        let mut catalog = deezer_catalog(&link, &data)?;
                        if link.kind == Kind::Track || !catalog.partial {
                            return Ok(catalog);
                        }
                        let mut offset = data["tracks"]["data"].as_array().map_or(0, Vec::len);
                        let mut next = data["tracks"]["next"].is_string()
                            || data["nb_tracks"]
                                .as_u64()
                                .is_some_and(|total| total > offset as u64);
                        let mut missing = catalog.tracks.len() < offset;
                        while next && offset < MAX_TRACKS {
                            let mut page =
                                Url::parse(&format!("https://api.deezer.com/{path}/tracks"))
                                    .map_err(AppError::internal)?;
                            page.query_pairs_mut()
                                .append_pair("index", &offset.to_string())
                                .append_pair("limit", "100");
                            let data = match client.json(&page, &["api.deezer.com"]) {
                                Ok(data) => data,
                                Err(_) => {
                                    client.check_cancel()?;
                                    break;
                                }
                            };
                            let Some(tracks) =
                                data["data"].as_array().filter(|items| !items.is_empty())
                            else {
                                break;
                            };
                            let available = (MAX_TRACKS - offset).min(tracks.len());
                            let previous = catalog.tracks.len();
                            catalog
                                .tracks
                                .extend(tracks.iter().take(available).filter_map(deezer_track));
                            missing |= catalog.tracks.len() - previous != tracks.len();
                            offset += tracks.len();
                            next = data["next"].is_string()
                                || data["total"]
                                    .as_u64()
                                    .is_some_and(|total| total > offset as u64);
                        }
                        catalog.partial = missing || next;
                        Ok(catalog)
                    }
                }
            },
            |_| {},
        )
        .await
    }
    #[cfg(not(windows))]
    {
        let _ = (link, cancel);
        Err(AppError::new(
            "CATALOG_UNAVAILABLE",
            "L’import de catalogues est disponible dans l’application Windows.",
        ))
    }
}

fn text(value: &Value) -> Option<String> {
    clean_text(value.as_str()?)
}

pub(crate) fn clean_text(value: &str) -> Option<String> {
    let text: String = value
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(300)
        .collect();
    (!text.is_empty()).then_some(text)
}

#[cfg(all(windows, feature = "desktop"))]
pub(crate) fn spotify_track_url(path: &str) -> Option<String> {
    let id = path.strip_prefix("/track/")?;
    spotify_id(id).then(|| format!("https://open.spotify.com/track/{id}"))
}

fn spotify_catalog(link: &Link, html: &str) -> Result<Catalog> {
    let json = spotify_script(html, "__NEXT_DATA__").ok_or_else(unavailable)?;
    let data: Value = serde_json::from_str(json).map_err(|_| unavailable())?;
    let entity = &data["props"]["pageProps"]["state"]["data"]["entity"];
    let expected_uri = format!("spotify:{}:{}", link.kind.path(), link.id);
    if entity["id"].as_str() != Some(link.id.as_str())
        || entity["uri"].as_str() != Some(expected_uri.as_str())
    {
        return Err(unavailable());
    }
    let tracks = if link.kind == Kind::Track {
        std::slice::from_ref(entity)
    } else {
        entity["trackList"]
            .as_array()
            .ok_or_else(unavailable)?
            .as_slice()
    };
    build_catalog(link, entity, tracks, |track| {
        let id = track["uri"].as_str()?.strip_prefix("spotify:track:")?;
        if !spotify_id(id) {
            return None;
        }
        let artist_names = track["artists"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|artist| text(&artist["name"]))
            .take(24)
            .collect::<Vec<_>>();
        let artist = if artist_names.is_empty() {
            text(&track["subtitle"])
        } else {
            Some(artist_names.join(", ").chars().take(300).collect())
        };
        Some(CatalogTrack {
            title: text(&track["title"])?,
            artist,
            duration: track["duration"].as_u64().map(|ms| ms as f64 / 1000.0),
            url: format!("https://open.spotify.com/track/{id}"),
        })
    })
}

fn spotify_script<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    let (_, after_id) = html.split_once(&format!("id=\"{id}\""))?;
    let (_, after_tag) = after_id.split_once('>')?;
    let (content, _) = after_tag.split_once("</script>")?;
    Some(content.trim())
}

fn spotify_playlist_count(link: &Link, page: &[u8]) -> Option<usize> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let encoded = spotify_script(std::str::from_utf8(page).ok()?, "initialState")?;
    let data: Value = serde_json::from_slice(&STANDARD.decode(encoded).ok()?).ok()?;
    let key = format!("spotify:playlist:{}", link.id);
    data["entities"]["items"][key]["content"]["totalCount"]
        .as_u64()?
        .try_into()
        .ok()
}

fn deezer_catalog(link: &Link, data: &Value) -> Result<Catalog> {
    let id = link.id.parse::<u64>().ok();
    if data["error"].is_object() || data["id"].as_u64() != id {
        return Err(unavailable());
    }
    let tracks = if link.kind == Kind::Track {
        std::slice::from_ref(data)
    } else {
        data["tracks"]["data"]
            .as_array()
            .ok_or_else(unavailable)?
            .as_slice()
    };
    let mut catalog = build_catalog(link, data, tracks, deezer_track)?;
    catalog.partial |= data["tracks"]["next"].is_string()
        || data["nb_tracks"]
            .as_u64()
            .is_some_and(|total| total > tracks.len() as u64);
    Ok(catalog)
}

fn deezer_track(track: &Value) -> Option<CatalogTrack> {
    let id = track["id"].as_u64().filter(|id| *id > 0)?;
    Some(CatalogTrack {
        title: text(&track["title"])?,
        artist: text(&track["artist"]["name"]),
        duration: track["duration"].as_u64().map(|seconds| seconds as f64),
        url: format!("https://www.deezer.com/track/{id}"),
    })
}

fn build_catalog(
    link: &Link,
    data: &Value,
    raw: &[Value],
    parse: impl FnMut(&Value) -> Option<CatalogTrack>,
) -> Result<Catalog> {
    let tracks: Vec<_> = raw.iter().take(MAX_TRACKS).filter_map(parse).collect();
    if tracks.is_empty() {
        return Err(unavailable());
    }
    let partial = tracks.len() != raw.len();
    Ok(Catalog {
        title: text(&data["title"]).ok_or_else(unavailable)?,
        url: link.public_url(),
        tracks,
        partial,
        total_tracks: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotify_reads_the_total_for_the_requested_playlist_only() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let link = Link::parse("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M").unwrap();
        let payload = br#"{"entities":{"items":{"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M":{"content":{"totalCount":168,"pagingInfo":{"nextOffset":30}}}}}}"#;
        let html = format!(
            "<script id=\"initialState\" type=\"text/plain\">{}</script>",
            STANDARD.encode(payload)
        );
        assert_eq!(spotify_playlist_count(&link, html.as_bytes()), Some(168));
        let other = Link::parse("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5N").unwrap();
        assert_eq!(spotify_playlist_count(&other, html.as_bytes()), None);
    }

    #[test]
    fn catalog_addresses_cannot_be_queued_as_audio() {
        for link in [
            "https://open.spotify.com/intl-fr/track/4PTG3Z6ehGkBFwjybzWkR8?si=info",
            "https://www.deezer.com/fr/album/302127",
        ] {
            assert!(is_catalog_link(link));
            assert!(security::validate_url(link).is_err());
        }
        for link in [
            "https://open.spotify.com.fake.test/track/4PTG3Z6ehGkBFwjybzWkR8",
            "https://user:pass@www.deezer.com/fr/album/302127",
            "https://www.deezer.com/fr/album/42949672960000000000000000",
        ] {
            assert!(!is_catalog_link(link));
        }
    }

    #[test]
    fn spotify_extracts_public_titles_without_preview_addresses() {
        let link = Link::parse("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M").unwrap();
        let html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"id":"37i9dQZF1DXcBWIGoYBM5M","uri":"spotify:playlist:37i9dQZF1DXcBWIGoYBM5M","title":"Exemple","trackList":[{"uri":"spotify:track:4PTG3Z6ehGkBFwjybzWkR8","title":"Titre","subtitle":"Artiste","duration":120000,"audioPreview":{"url":"https://example.test/preview.mp3"}}]}}}}}}</script>"#;
        let catalog = spotify_catalog(&link, html).unwrap();
        assert_eq!(catalog.tracks[0].artist.as_deref(), Some("Artiste"));
        assert_eq!(catalog.tracks[0].duration, Some(120.0));
        assert!(serde_json::to_string(&catalog)
            .unwrap()
            .contains("spotify.com/track/"));
        assert!(!serde_json::to_string(&catalog)
            .unwrap()
            .contains("preview.mp3"));
    }

    #[test]
    fn deezer_flags_partial_playlists_without_following_provider_urls() {
        let link = Link::parse("https://www.deezer.com/playlist/12").unwrap();
        let data = serde_json::json!({"id":12,"title":"Liste","nb_tracks":2,"tracks":{"next":"https://private.test","data":[{"id":42,"title":"Titre","artist":{"name":"Artiste"}}]}});
        let catalog = deezer_catalog(&link, &data).unwrap();
        assert!(catalog.partial);
        assert_eq!(catalog.tracks[0].url, "https://www.deezer.com/track/42");
    }
}
