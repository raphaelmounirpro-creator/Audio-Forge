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
    let artists = artist_names(track.artist.as_deref().unwrap_or(""));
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
    if artists.is_empty() {
        return Ok(None);
    }
    let query: String = format!("{} {}", artists.join(" "), clean_title(&title, &artists).0)
        .trim()
        .chars()
        .take(200)
        .collect();
    let mut visited = HashSet::new();
    let mut search_error = None;
    let mut access_error = None;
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
                if matches!(
                    error.code.as_str(),
                    "MEDIA_LOGIN_REQUIRED" | "MEDIA_RATE_LIMITED"
                ) {
                    access_error.get_or_insert(error);
                } else {
                    search_error.get_or_insert(error);
                }
                continue;
            }
        };
        let mut matches = Vec::new();
        let candidates = ordered_candidates(&results, &title, &artists, track.duration);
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
                    if matches!(
                        error.code.as_str(),
                        "MEDIA_LOGIN_REQUIRED" | "MEDIA_RATE_LIMITED"
                    ) {
                        access_error.get_or_insert(error);
                    } else {
                        search_error.get_or_insert(error);
                    }
                    continue;
                }
                _ => continue,
            };
            if let Some(rank) = rank(
                &media,
                &title,
                &artists,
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
    if let Some(error) = access_error {
        return Err(error);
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
    artists: &[String],
    duration: Option<f64>,
) -> Vec<&'a PlaylistEntry> {
    let mut candidates: Vec<_> = results
        .iter()
        .filter(|item| matches_title(&item.title, title, artists))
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

fn artist_names(credit: &str) -> Vec<String> {
    let separator = if credit.contains(",\u{a0}") {
        ",\u{a0}"
    } else {
        ","
    };
    credit
        .split(separator)
        .map(normalize)
        .filter(|artist| !artist.is_empty())
        .collect()
}

fn strip_presentation(value: &str) -> &str {
    [
        " official music video",
        " official video",
        " official audio",
        " video officielle",
        " audio officiel",
        " clip officiel",
        " visualizer officiel",
        " official visualizer",
        " official lyric video",
        " lyrics",
        " lyric video",
        " cc by 4 0",
        " cc by",
    ]
    .iter()
    .find_map(|suffix| value.strip_suffix(suffix))
    .unwrap_or(value)
}

fn clean_title<'a>(value: &'a str, artists: &[String]) -> (&'a str, Option<&'static str>) {
    let value = strip_presentation(value);
    let (value, version) = [" original mix", " single version"]
        .into_iter()
        .find_map(|suffix| value.strip_suffix(suffix).map(|name| (name, Some(suffix))))
        .unwrap_or((value, None));
    let value = [" feat ", " featuring ", " ft ", " with ", " avec "]
        .into_iter()
        .find_map(|marker| {
            let (name, guest) = value.rsplit_once(marker)?;
            let known_guest = artists.iter().skip(1).any(|artist| artist == guest)
                || (artists.len() > 2 && artists[1..].join(" ") == guest);
            known_guest.then_some(name)
        })
        .unwrap_or(value);
    (value, version)
}

fn matches_title(value: &str, title: &str, artists: &[String]) -> bool {
    let candidate = normalize(value);
    let candidate = strip_presentation(&candidate);
    let (title, version) = clean_title(title, artists);
    let matches = |value| {
        let (actual, actual_version) = clean_title(value, artists);
        actual == title
            && (actual_version.is_none() || version.is_none() || actual_version == version)
    };
    if matches(candidate) {
        return true;
    }
    let full_credit = artists.join(" ");
    [full_credit.as_str(), artists[0].as_str()]
        .iter()
        .any(|credit| {
            candidate
                .strip_prefix(credit)
                .and_then(|title| title.strip_prefix(' '))
                .is_some_and(matches)
                || candidate
                    .strip_suffix(credit)
                    .and_then(|title| title.strip_suffix(' '))
                    .is_some_and(matches)
        })
}

type Rank = (bool, bool, u32, std::cmp::Reverse<u32>);

fn rank(
    media: &Media,
    title: &str,
    artists: &[String],
    duration: Option<f64>,
    from_music: bool,
) -> Option<Rank> {
    if media.is_playlist
        || !media.formats.iter().any(|format| format.audio)
        || !matches_title(&media.title, title, artists)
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
    let primary = &artists[0];
    let full_credit = artists.join(" ");
    let artist_credit = media.music.artist.as_deref().is_some_and(|credit| {
        let credit = normalize(credit);
        credit == *primary || credit == full_credit
    });
    let topic = channel == format!("{primary} topic") || channel == format!("{full_credit} topic");
    let vevo = channel.replace(' ', "") == format!("{}vevo", primary.replace(' ', ""));
    if !artist_credit && channel != *primary && channel != full_credit && !topic && !vevo {
        return None;
    }
    let official = topic
        || vevo
        || (from_music && artist_credit)
        || (media.music.verified_channel && channel == *primary);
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
            rank(
                &official,
                "ete",
                &artist_names("Artiste"),
                Some(200.0),
                true
            ) > rank(
                &ordinary,
                "ete",
                &artist_names("Artiste"),
                Some(200.0),
                false
            )
        );
        assert!(rank(
            &candidate("Été (Live)", "Artiste - Topic", 200),
            "ete",
            &artist_names("Artiste"),
            Some(200.0),
            true
        )
        .is_none());
        assert!(rank(
            &candidate("Été", "Autre interprète", 200),
            "ete",
            &artist_names("Artiste"),
            Some(200.0),
            false
        )
        .is_none());
        assert!(rank(
            &candidate("Été", "Artiste - Topic", 180),
            "ete",
            &artist_names("Artiste"),
            Some(200.0),
            true
        )
        .is_none());
    }

    #[test]
    fn matches_official_visualizers_with_the_right_artist_and_duration() {
        let official = candidate("VALD - DIEU MERCI (Visualizer officiel)", "VALD", 260);
        let artists = artist_names("Vald");
        assert!(rank(&official, "dieu merci", &artists, Some(260.253), false).is_some());
        assert!(rank(&official, "dieu merci", &artists, Some(183.0), false).is_none());
        let cover = candidate(
            "VALD - DIEU MERCI (Visualizer officiel)",
            "Autre artiste",
            260,
        );
        assert!(rank(&cover, "dieu merci", &artists, Some(260.253), false).is_none());
        let remix = candidate(
            "VALD - DIEU MERCI (Remix) (Official Visualizer)",
            "VALD",
            260,
        );
        assert!(rank(&remix, "dieu merci", &artists, Some(260.253), false).is_none());
    }

    #[test]
    fn matches_catalog_credits_and_standard_editions_with_matching_duration() {
        let artists = artist_names("LL COOL J,\u{a0}Eminem");
        let title = normalize("Murdergram Deux (feat. Eminem)");
        let same_recording = candidate(
            "LL COOL J - Murdergram Deux ft. Eminem",
            "LL COOL J - Topic",
            185,
        );
        assert!(rank(&same_recording, &title, &artists, Some(185.456), true).is_some());
        let unrelated_guest = candidate(
            "Murdergram Deux ft. Autre artiste",
            "LL COOL J - Topic",
            185,
        );
        assert!(rank(&unrelated_guest, &title, &artists, Some(185.456), true).is_none());
        let track = candidate("Push Up", "Creeds - Topic", 240);
        let artists = artist_names("Creeds");
        assert!(rank(&track, "push up original mix", &artists, Some(240.0), true).is_some());
        assert!(rank(&track, "push up original mix", &artists, Some(180.0), true).is_none());
        let remix = candidate("Push Up (Remix)", "Creeds - Topic", 240);
        assert!(rank(&remix, "push up original mix", &artists, Some(240.0), true).is_none());
        assert_eq!(
            artist_names("Earth, Wind & Fire,\u{a0}The Emotions"),
            ["earth wind fire", "the emotions"]
        );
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
        let artists = artist_names("Vald");
        let ordered = ordered_candidates(&results, "dieu merci", &artists, Some(260.253));
        assert_eq!(
            ordered
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["3", "2", "0", "1"]
        );
        let original_order = ordered_candidates(&results, "dieu merci", &artists, None);
        assert_eq!(original_order[0].id, "0");
    }
}
