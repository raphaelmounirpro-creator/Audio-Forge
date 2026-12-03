//! Wikimedia Commons. `File:` pages go through the MediaWiki API and keep the
//! yt-dlp identity `wikimedia:<page id>`. Direct uploads keep the identity of
//! the generic extractor, which is the exact link.
//!
//! To update: the API fields used are `imageinfo` (url, size, mime, mediatype,
//! user, extmetadata.ObjectName) and `videoinfo.derivatives` (src, type,
//! transcodekey, height). See <https://www.mediawiki.org/wiki/API:Imageinfo>.
use super::{decode_segment, extension, unsupported, Extractor, Stream, Variant};
use crate::{
    domain::{DownloadRequest, Media, MediaFormat},
    error::{AppError, Result},
    net::{Client, Hosts},
};
use serde_json::Value;
use url::Url;

const PAGE_HOST: &str = "commons.wikimedia.org";
const UPLOAD_HOST: &str = "upload.wikimedia.org";
const API_HOSTS: Hosts = &[PAGE_HOST];
const MEDIA_HOSTS: Hosts = &[UPLOAD_HOST];

pub(super) struct Wikimedia;

enum Link {
    /// `File:Name.ext`, as MediaWiki names the page.
    Page(String),
    Upload { title: String, ext: &'static str },
}

fn link(url: &Url) -> Option<Link> {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    match url.host_str()? {
        PAGE_HOST => {
            let title = decode_segment(url.path().strip_prefix("/wiki/")?)?;
            let name = title.strip_prefix("File:")?;
            (name.contains('.') && !name.contains(['#', '<', '>', '[', ']', '|', '{', '}']))
                .then(|| Link::Page(title.clone()))
        }
        UPLOAD_HOST if url.query().is_none() => {
            let mut parts = url.path().strip_prefix("/wikipedia/commons/")?.split('/');
            let (directory, bucket, filename) = (parts.next()?, parts.next()?, parts.next()?);
            if parts.next().is_some()
                || directory.len() != 1
                || bucket.len() != 2
                || !bucket.starts_with(directory)
                || !bucket
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            {
                return None;
            }
            let name = decode_segment(filename)?;
            if name.contains(['?', '#', '%']) {
                return None;
            }
            let ext = extension(&name)?;
            let title = name.rsplit_once('.')?.0.trim().to_owned();
            (!title.is_empty()).then_some(Link::Upload { title, ext })
        }
        _ => None,
    }
}

impl Extractor for Wikimedia {
    fn handles(&self, url: &Url) -> bool {
        link(url).is_some()
    }

    fn analyze(&self, client: &Client, url: &Url, _start: u32) -> Result<Media> {
        match link(url).ok_or_else(unsupported)? {
            Link::Page(title) => {
                let file = File::parse(&client.json(&api(&title), API_HOSTS)?)?;
                Ok(Media {
                    id: file.page_id.to_string(),
                    url: url.as_str().into(),
                    title: file.title,
                    creator: file.creator,
                    duration: file.duration,
                    music: Default::default(),
                    formats: file.variants.iter().map(Variant::format).collect(),
                    entries: Vec::new(),
                    is_playlist: false,
                    media_key: Some(format!("wikimedia:{}", file.page_id)),
                    next_start: None,
                })
            }
            Link::Upload { title, ext } => {
                let response = client.head(url, MEDIA_HOSTS)?;
                let mime = response.header("Content-Type")?.unwrap_or_default();
                if !super::accepts(ext, &mime) {
                    return Err(not_media());
                }
                Ok(Media {
                    id: title.clone(),
                    url: url.as_str().into(),
                    title,
                    creator: None,
                    duration: None,
                    music: Default::default(),
                    formats: vec![MediaFormat {
                        audio_codec: None,
                        audio_bitrate: None,
                        file_size: None,
                        id: ext.into(),
                        ext: ext.into(),
                        height: None,
                        audio: false,
                        video: false,
                    }],
                    entries: Vec::new(),
                    is_playlist: false,
                    media_key: None,
                    next_start: None,
                })
            }
        }
    }

    fn stream(&self, client: &Client, url: &Url, request: &DownloadRequest) -> Result<Stream> {
        match link(url).ok_or_else(unsupported)? {
            Link::Page(title) => {
                let file = File::parse(&client.json(&api(&title), API_HOSTS)?)?;
                Ok(super::choose(&file.variants, request)?.stream(MEDIA_HOSTS))
            }
            Link::Upload { ext, .. } => Ok(Stream {
                url: url.clone(),
                hosts: MEDIA_HOSTS,
                ext,
                size: None,
            }),
        }
    }
}

fn api(title: &str) -> Url {
    let mut url = Url::parse("https://commons.wikimedia.org/w/api.php").expect("URL fixe");
    url.query_pairs_mut()
        .append_pair("action", "query")
        .append_pair("format", "json")
        .append_pair("formatversion", "2")
        .append_pair("redirects", "1")
        .append_pair("titles", title)
        .append_pair("prop", "imageinfo|videoinfo")
        .append_pair("iiprop", "url|size|mime|mediatype|user|extmetadata")
        .append_pair("iiextmetadatafilter", "ObjectName")
        .append_pair("viprop", "derivatives");
    url
}

fn not_media() -> AppError {
    AppError::new(
        "INVALID_MEDIA",
        "Ce fichier Wikimedia ne contient ni audio ni vidéo.",
    )
}

#[derive(Debug)]
struct File {
    page_id: u64,
    title: String,
    creator: Option<String>,
    duration: Option<f64>,
    variants: Vec<Variant>,
}

impl File {
    fn parse(data: &Value) -> Result<Self> {
        let page = &data["query"]["pages"][0];
        let info = &page["imageinfo"][0];
        let page_id = page["pageid"].as_u64().filter(|_| info.is_object()).ok_or_else(|| {
            AppError::new("MEDIA_UNAVAILABLE", "Ce fichier Wikimedia est introuvable.")
        })?;
        let (audio, video) = match info["mediatype"].as_str() {
            Some("AUDIO") => (true, false),
            Some("VIDEO") => (true, true),
            _ => return Err(not_media()),
        };
        let mut source = info["url"]
            .as_str()
            .and_then(|url| Url::parse(url).ok())
            .filter(|url| url.host_str() == Some(UPLOAD_HOST) && url.scheme() == "https")
            .ok_or_else(not_media)?;
        source.set_query(None);
        let ext = source
            .path_segments()
            .and_then(|mut segments| segments.next_back())
            .and_then(decode_segment)
            .and_then(|name| extension(&name))
            .ok_or_else(not_media)?;
        let mut variants: Vec<Variant> = page["videoinfo"][0]["derivatives"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, item)| derivative(index, item))
            .collect();
        variants.push(Variant {
            id: "source".into(),
            url: source,
            ext,
            height: video.then(|| number(&info["height"])).flatten(),
            audio,
            video,
            size: info["size"].as_u64(),
            original: true,
        });
        let name = page["title"].as_str().unwrap_or_default();
        let fallback = name
            .strip_prefix("File:")
            .unwrap_or(name)
            .rsplit_once('.')
            .map_or(name, |(stem, _)| stem)
            .replace('_', " ");
        Ok(Self {
            page_id,
            title: text(&info["extmetadata"]["ObjectName"]["value"]).unwrap_or(fallback),
            creator: text(&info["user"]),
            duration: info["duration"].as_f64().filter(|d| d.is_finite() && *d >= 0.0),
            variants,
        })
    }
}

/// A transcoded copy, such as `480p.vp9.webm` or `mp3`.
fn derivative(index: usize, item: &Value) -> Option<Variant> {
    let url = Url::parse(item["src"].as_str()?).ok()?;
    if url.host_str() != Some(UPLOAD_HOST) || url.scheme() != "https" || url.query().is_some() {
        return None;
    }
    let ext = extension(item["transcodekey"].as_str()?)
        .or_else(|| extension(&format!("x.{}", item["transcodekey"].as_str()?)))?;
    let kind = item["type"].as_str().unwrap_or_default().to_ascii_lowercase();
    let codecs = kind.split_once("codecs=").map_or("", |(_, codecs)| codecs);
    let video = kind.starts_with("video/")
        && (codecs.is_empty() || ["vp8", "vp9", "av01", "av1", "theora", "avc", "mp4v"].iter().any(|c| codecs.contains(c)));
    let audio = kind.starts_with("audio/")
        || codecs.is_empty() && !super::audio_only(ext) && kind.starts_with("video/webm")
        || ["opus", "vorbis", "mp4a", "mp3", "flac"].iter().any(|c| codecs.contains(c));
    Some(Variant {
        id: index.to_string(),
        url,
        ext,
        height: video.then(|| number(&item["height"])).flatten(),
        audio,
        video,
        size: None,
        original: false,
    })
}

fn number(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
}

fn text(value: &Value) -> Option<String> {
    let text: String = value.as_str()?.chars().filter(|c| !c.is_control()).take(500).collect();
    let text = text.trim();
    (!text.is_empty() && !text.contains('<')).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_canonical_commons_pages_or_uploads() {
        let page = Url::parse("https://commons.wikimedia.org/wiki/File:Un_%C3%A9t%C3%A9.webm?uselang=fr").unwrap();
        assert!(matches!(link(&page), Some(Link::Page(title)) if title == "File:Un_été.webm"));
        let upload =
            Url::parse("https://upload.wikimedia.org/wikipedia/commons/3/38/Un_%C3%A9t%C3%A9.webm").unwrap();
        assert!(matches!(link(&upload), Some(Link::Upload { title, ext: "webm" }) if title == "Un_été"));
        for url in [
            "http://upload.wikimedia.org/wikipedia/commons/3/38/test.webm",
            "https://upload.wikimedia.org.evil.invalid/wikipedia/commons/3/38/test.webm",
            "https://name@upload.wikimedia.org/wikipedia/commons/3/38/test.webm",
            "https://upload.wikimedia.org:444/wikipedia/commons/3/38/test.webm",
            "https://upload.wikimedia.org/wikipedia/commons/thumb/3/38/test.webm",
            "https://upload.wikimedia.org/wikipedia/commons/3/34/test.webm?token=x",
            "https://upload.wikimedia.org/wikipedia/commons/3/38/x%2Ftest.webm",
            "https://upload.wikimedia.org/wikipedia/commons/3/38/x%00test.webm",
            "https://upload.wikimedia.org/wikipedia/commons/3/38/image.jpg",
            "https://commons.wikimedia.org/wiki/Category:Videos",
            "https://commons.wikimedia.org/wiki/File:Sans_extension",
            "https://commons.wikimedia.org/w/index.php?title=File:A.webm",
        ] {
            assert!(link(&Url::parse(url).unwrap()).is_none(), "{url}");
        }
    }

    /// Shape of the API answer recorded for the CC BY-SA video bumper.
    fn bumper() -> Value {
        serde_json::json!({"query": {"pages": [{
            "pageid": 88799103,
            "title": "File:CC BY-SA video bumper.webm",
            "imageinfo": [{
                "user": "Eatcha", "size": 2677309, "height": 1080, "duration": 4.978,
                "url": "https://upload.wikimedia.org/wikipedia/commons/3/38/CC_BY-SA_video_bumper.webm?utm_source=commons.wikimedia.org",
                "extmetadata": {"ObjectName": {"value": "CC BY-SA video bumper"}},
                "mime": "video/webm", "mediatype": "VIDEO"
            }],
            "videoinfo": [{"derivatives": [
                {"src": "https://upload.wikimedia.org/wikipedia/commons/transcoded/3/38/CC_BY-SA_video_bumper.webm/CC_BY-SA_video_bumper.webm.240p.vp9.webm",
                 "type": "video/webm; codecs=\"vp9, opus\"", "transcodekey": "240p.vp9.webm", "height": 240},
                {"src": "https://upload.wikimedia.org/wikipedia/commons/transcoded/3/38/CC_BY-SA_video_bumper.webm/CC_BY-SA_video_bumper.webm.360p.mpeg4.mov",
                 "type": "video/quicktime; codecs=\"mp4v\"", "transcodekey": "360p.mpeg4.mov", "height": 360},
                {"src": "https://evil.test/x.webm", "type": "video/webm", "transcodekey": "480p.vp9.webm", "height": 480}
            ]}]
        }]}})
    }

    #[test]
    fn api_answer_gives_yt_dlp_identity_and_formats() {
        let file = File::parse(&bumper()).unwrap();
        assert_eq!(file.page_id, 88799103);
        assert_eq!(file.title, "CC BY-SA video bumper");
        assert_eq!(file.creator.as_deref(), Some("Eatcha"));
        assert_eq!(file.duration, Some(4.978));
        let summary: Vec<_> = file
            .variants
            .iter()
            .map(|v| (v.id.as_str(), v.ext, v.height, v.audio, v.video))
            .collect();
        assert_eq!(
            summary,
            [
                ("0", "webm", Some(240), true, true),
                ("1", "mov", Some(360), false, true),
                ("source", "webm", Some(1080), true, true),
            ]
        );
        let source = &file.variants[2];
        assert_eq!(source.url.query(), None);
        assert_eq!(source.size, Some(2677309));
    }

    #[test]
    fn missing_pages_and_images_are_refused_in_french() {
        let missing = serde_json::json!({"query": {"pages": [{"title": "File:X.webm", "missing": true}]}});
        assert_eq!(File::parse(&missing).unwrap_err().code, "MEDIA_UNAVAILABLE");
        let mut image = bumper();
        image["query"]["pages"][0]["imageinfo"][0]["mediatype"] = "BITMAP".into();
        assert_eq!(File::parse(&image).unwrap_err().code, "INVALID_MEDIA");
    }
}
