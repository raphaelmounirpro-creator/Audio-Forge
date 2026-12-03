use crate::{
    catalog::CatalogTrack,
    domain::{Media, PlaylistEntry},
    engine::{self, MusicSource},
    error::{AppError, Result},
    process,
    tools::Tools,
};
use std::{collections::HashSet, time::Duration};
use tokio::sync::watch;

pub async fn resolve(
    tools: &Tools,
    track: &CatalogTrack,
    cancel: &mut watch::Receiver<bool>,
) -> Result<Option<Media>> {
    let title = normalize(&track.title);
    let artist = normalize(track.artist.as_deref().unwrap_or(""));
    if title.is_empty()
        || track.title.chars().count() > 300
        || track.title.chars().any(char::is_control)
        || track
            .artist
            .as_deref()
            .is_some_and(|value| value.chars().count() > 300 || value.chars().any(char::is_control))
        || track
            .duration
            .is_some_and(|duration| !duration.is_finite() || !(1.0..=36000.0).contains(&duration))
    {
        return Err(AppError::new(
            "INVALID_SEARCH",
            "Les métadonnées de ce titre ne permettent pas une recherche fiable.",
        ));
    }
    if artist.is_empty() {
        return Ok(None);
    }
    let query: String = format!("{} {}", track.artist.as_deref().unwrap_or(""), track.title)
        .trim()
        .chars()
        .take(200)
        .collect();
    let mut visited = HashSet::new();
    let mut search_error = None;
    let mut analyzed = false;
    for source in [
        MusicSource::YoutubeMusic,
        MusicSource::Youtube,
        MusicSource::SoundCloud,
    ] {
        if *cancel.borrow() {
            return Err(process::cancelled());
        }
        let results = match engine::search_music_on(tools, &query, source, cancel).await {
            Ok(items) => items,
            Err(error) if *cancel.borrow() => return Err(error),
            Err(error) => {
                search_error = Some(error);
                continue;
            }
        };
        let mut matches = Vec::new();
        let candidates = ordered_candidates(&results, &title, &artist, track.duration);
        for item in candidates
            .into_iter()
            .filter(|item| visited.insert(item.url.clone()))
            .take(3)
        {
            let media = match tokio::time::timeout(
                Duration::from_secs(30),
                engine::analyze(tools, &item.url, 1, cancel),
            )
            .await
            {
                Ok(Ok(media)) => {
                    analyzed = true;
                    media
                }
                _ if *cancel.borrow() => return Err(process::cancelled()),
                Ok(Err(error)) => {
                    search_error = Some(error);
                    continue;
                }
                _ => continue,
            };
            if let Some(rank) = rank(
                &media,
                &title,
                &artist,
                track.duration,
                source == MusicSource::YoutubeMusic,
            ) {
                matches.push((rank, media));
            }
        }
        if let Some((_, media)) = matches.into_iter().max_by_key(|(rank, _)| *rank) {
            return Ok(Some(media));
        }
    }
    if !analyzed {
        if let Some(error) = search_error {
            return Err(error);
        }
    }
    Ok(None)
}

fn ordered_candidates<'a>(
    results: &'a [PlaylistEntry],
    title: &str,
    artist: &str,
    duration: Option<f64>,
) -> Vec<&'a PlaylistEntry> {
    let mut candidates: Vec<_> = results
        .iter()
        .filter(|item| matches_title(&item.title, title, artist))
        .collect();
    if let Some(expected) = duration {
        candidates.sort_by_key(|item| match item.duration {
            Some(actual) if (actual - expected).abs() <= duration_limit(expected) => 0,
            None => 1,
            Some(_) => 2,
        });
    }
    candidates
}

fn duration_limit(expected: f64) -> f64 {
    (expected * 0.035).clamp(4.0, 9.0)
}

fn normalize(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .map(|ch| match ch {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            ch if ch.is_alphanumeric() => ch,
            _ => ' ',
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn matches_title(value: &str, title: &str, artist: &str) -> bool {
    let candidate = normalize(value);
    let candidate = [
        " official music video",
        " official video",
        " official audio",
        " audio officiel",
        " clip officiel",
        " visualizer officiel",
        " official visualizer",
        " lyrics",
        " lyric video",
        " cc by 4 0",
        " cc by",
    ]
    .iter()
    .find_map(|suffix| candidate.strip_suffix(suffix))
    .unwrap_or(&candidate);
    candidate == title
        || candidate == format!("{artist} {title}")
        || candidate == format!("{title} {artist}")
}

type Rank = (bool, bool, u32, std::cmp::Reverse<u32>);

fn rank(
    media: &Media,
    title: &str,
    artist: &str,
    duration: Option<f64>,
    from_music: bool,
) -> Option<Rank> {
    if media.is_playlist
        || !media.formats.iter().any(|format| format.audio)
        || !matches_title(&media.title, title, artist)
    {
        return None;
    }
    let channel = normalize(
        media
            .music
            .channel
            .as_deref()
            .or(media.creator.as_deref())
            .unwrap_or(""),
    );
    let artist_credit = media
        .music
        .artist
        .as_deref()
        .is_some_and(|credit| normalize(credit) == artist);
    let topic = channel == format!("{artist} topic");
    let vevo = channel.replace(' ', "") == format!("{}vevo", artist.replace(' ', ""));
    if !artist_credit && channel != artist && !topic && !vevo {
        return None;
    }
    let official = topic
        || vevo
        || (from_music && artist_credit)
        || (media.music.verified_channel && channel == artist);
    let difference = match duration {
        Some(expected) => {
            let difference =
                (media.duration.filter(|duration| duration.is_finite())? - expected).abs();
            if difference > duration_limit(expected) {
                return None;
            }
            (difference * 100.0) as u32
        }
        None if official => 0,
        None => return None,
    };
    Some((
        official,
        media.music.thumbnail.is_some(),
        media.music.audio_bitrate.unwrap_or(0.0) as u32,
        std::cmp::Reverse(difference),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(title: &str, channel: &str, duration: u32) -> Media {
        engine::parse_media(&serde_json::json!({
            "id": "test1",
            "title": title,
            "channel": channel,
            "duration": duration,
            "formats": [{"format_id":"one","protocol":"https","acodec":"opus","vcodec":"none","abr":150}]
        }).to_string(), "https://music.youtube.com/watch?v=test").unwrap()
    }

    #[test]
    fn chooses_official_audio_and_rejects_covers_and_versions() {
        let official = candidate("Été (Official Audio)", "Artiste - Topic", 202);
        let ordinary = candidate("Été", "Artiste", 200);
        assert!(
            rank(&official, "ete", "artiste", Some(200.0), true)
                > rank(&ordinary, "ete", "artiste", Some(200.0), false)
        );
        assert!(rank(
            &candidate("Été (Live)", "Artiste - Topic", 200),
            "ete",
            "artiste",
            Some(200.0),
            true
        )
        .is_none());
        assert!(rank(
            &candidate("Été", "Autre interprète", 200),
            "ete",
            "artiste",
            Some(200.0),
            false
        )
        .is_none());
        assert!(rank(
            &candidate("Été", "Artiste - Topic", 180),
            "ete",
            "artiste",
            Some(200.0),
            true
        )
        .is_none());
    }

    #[test]
    fn matches_official_visualizers_with_the_right_artist_and_duration() {
        let official = candidate("VALD - DIEU MERCI (Visualizer officiel)", "VALD", 260);
        assert!(rank(&official, "dieu merci", "vald", Some(260.253), false).is_some());
        assert!(rank(&official, "dieu merci", "vald", Some(183.0), false).is_none());
        let cover = candidate("VALD - DIEU MERCI (Visualizer officiel)", "Autre artiste", 260);
        assert!(rank(&cover, "dieu merci", "vald", Some(260.253), false).is_none());
        let remix = candidate("VALD - DIEU MERCI (Remix) (Official Visualizer)", "VALD", 260);
        assert!(rank(&remix, "dieu merci", "vald", Some(260.253), false).is_none());
    }

    #[test]
    fn checks_a_matching_duration_before_spending_the_search_budget() {
        let results: Vec<_> = [Some(183.0), Some(900.0), None, Some(260.0)]
            .into_iter()
            .enumerate()
            .map(|(index, duration)| PlaylistEntry {
                id: index.to_string(),
                url: format!("https://www.youtube.com/watch?v={index}"),
                title: "VALD - DIEU MERCI (Visualizer officiel)".into(),
                duration,
                creator: Some("Vald".into()),
                media_key: None,
            })
            .collect();
        let ordered = ordered_candidates(&results, "dieu merci", "vald", Some(260.253));
        assert_eq!(ordered.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["3", "2", "0", "1"]);
        let original_order = ordered_candidates(&results, "dieu merci", "vald", None);
        assert_eq!(original_order[0].id, "0");
    }
}
