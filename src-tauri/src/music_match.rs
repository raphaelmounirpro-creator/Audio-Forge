use crate::{
    catalog::{self, CatalogTrack},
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
    let recovered;
    let track = if artist_names(track.artist.as_deref().unwrap_or("")).is_empty() {
        let url = catalog::track_identity(&track.url).ok_or_else(missing_credit)?;
        recovered = catalog::import(&url, cancel).await?;
        recovered.tracks.iter()
            .find(|candidate| candidate.url == url)
            .ok_or_else(missing_credit)?
    } else {
        track
    };
    let title = normalize(&track.title);
    let artists = artist_names(track.artist.as_deref().unwrap_or(""));
    if artists.is_empty() {
        return Err(missing_credit());
    }
    let query = search_query(track, &title, &artists);
    let mut visited = HashSet::new();
    let mut search_error = None;
    let mut analysis_error = None;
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
        let results = match engine::search_music_on(tools, &query, source, 12, cancel).await {
            Ok(items) => items,
            Err(error) if *cancel.borrow() => return Err(error),
            Err(error) => {
                let error = source_error(error, source, false);
                if matches!(
                    error.code.as_str(),
                    "MEDIA_LOGIN_REQUIRED" | "MEDIA_RATE_LIMITED" | "MEDIA_PREMIUM_REQUIRED"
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
                    let error = source_error(error, source, true);
                    if matches!(
                        error.code.as_str(),
                        "MEDIA_LOGIN_REQUIRED" | "MEDIA_RATE_LIMITED" | "MEDIA_PREMIUM_REQUIRED"
                    ) {
                        access_error.get_or_insert(error);
                    } else {
                        analysis_error.get_or_insert(error);
                    }
                    continue;
                }
                Err(_) => {
                    analysis_error.get_or_insert_with(|| source_error(
                        AppError::new("PROCESS_TIMEOUT", "La vérification de la source a expiré."),
                        source,
                        true,
                    ));
                    continue;
                }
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
        if let Some(error) = analysis_error.or(search_error) {
            return Err(error);
        }
    }
    Ok(None)
}

fn missing_credit() -> AppError {
    AppError::new(
        "MISSING_CATALOG_ARTIST",
        "Le catalogue n’indique pas d’artiste pour confirmer une source.",
    )
}

fn search_query(track: &CatalogTrack, title: &str, artists: &[String]) -> String {
    let first_credit = track.artist.as_deref().unwrap_or("")
        .split(',').next().unwrap_or("").trim();
    let (name, edition) = clean_title(title, artists);
    // Keep the catalogue spelling, accents and edition in the search when possible.
    // Remove a recognised guest list when it would dominate the query.
    let query = if title == format!("{name}{}", edition.unwrap_or("")) {
        format!("{} {first_credit}", track.title.trim())
    } else {
        format!("{name}{} {first_credit}", edition.unwrap_or(""))
    };
    query.chars().take(200).collect()
}

fn source_error(error: AppError, source: MusicSource, analyzing: bool) -> AppError {
    let provider = match source {
        MusicSource::YoutubeMusic => "YouTube Music",
        MusicSource::Youtube => "YouTube",
        MusicSource::SoundCloud => "SoundCloud",
    };
    let stage = if analyzing { "Vérification d’une source" } else { "Recherche de titres" };
    AppError {
        code: error.code,
        message: format!("{stage} sur {provider}. {}", error.message),
    }
}

fn ordered_candidates<'a>(
    results: &'a [PlaylistEntry],
    title: &str,
    artists: &[String],
    duration: Option<f64>,
) -> Vec<&'a PlaylistEntry> {
    let mut candidates: Vec<_> = results
        .iter()
        .filter(|item| {
            matches_title(&item.title, title, artists)
                || duration.zip(item.duration).is_some_and(|(expected, actual)| {
                    (actual - expected).abs() <= duration_limit(expected)
                        && item.creator.as_deref().is_some_and(|creator| {
                            let channel = normalize(creator);
                            channel_credit(&channel, artists)
                        })
                })
        })
        .collect();
    candidates.sort_by_key(|item| {
        let timing = match (duration, item.duration) {
            (Some(expected), Some(actual)) => {
                u8::from((actual - expected).abs() > duration_limit(expected)) * 2
            }
            (Some(_), None) => 1,
            _ => 0,
        };
        (timing, !matches_title(&item.title, title, artists))
    });
    candidates
}

fn duration_limit(expected: f64) -> f64 {
    (expected * 0.035).clamp(4.0, 9.0)
}

fn normalize(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .filter(|ch| !matches!(ch, '\u{0300}'..='\u{036f}'))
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
        " clip officiel hd",
        " audio officiel",
        " clip officiel",
        " visualizer officiel",
        " official visualizer",
        " official lyric video",
        " lyric video officiel",
        " official video hd",
        " official audio hd",
        " official clip",
        " lyrics",
        " lyric video",
        " cc by 4 0",
        " cc by",
    ]
    .iter()
    .find_map(|suffix| value.strip_suffix(suffix))
    .unwrap_or(value)
}

fn channel_credit(channel: &str, artists: &[String]) -> bool {
    let primary = &artists[0];
    let full = artists.join(" ");
    let credit = channel.strip_suffix(" topic").unwrap_or(channel);
    credit == primary.as_str() || credit == full.as_str()
        || channel.replace(' ', "") == format!("{}vevo", primary.replace(' ', ""))
}

fn known_guests(mut credit: &str, artists: &[String]) -> bool {
    while !credit.is_empty() {
        let next = artists.iter().skip(1)
            .flat_map(|artist| [artist.as_str(), artist.strip_prefix("l ").unwrap_or(artist)])
            .filter(|artist| credit == *artist || credit.strip_prefix(artist).is_some_and(|tail| tail.starts_with(' ')))
            .max_by_key(|artist| artist.len());
        let Some(artist) = next else { return false };
        credit = credit[artist.len()..].trim_start();
    }
    true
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
            known_guests(guest, artists).then_some(name)
        })
        .unwrap_or(value);
    (value, version)
}

fn matches_title(value: &str, title: &str, artists: &[String]) -> bool {
    let candidate = normalize(value);
    let candidate = strip_presentation(&candidate);
    let (title, version) = clean_title(title, artists);
    let title = comparable_title(title);
    let matches = |value| {
        let (actual, actual_version) = clean_title(value, artists);
        let actual = comparable_title(actual);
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

fn comparable_title(title: &str) -> String {
    let mut words = title.split_whitespace().peekable();
    let mut comparable = Vec::new();
    while let Some(word) = words.next() {
        let word = match word {
            "remasterise" | "remastered" => "remaster",
            "n" | "nº" | "nr" | "numero" | "number"
                if words.peek().is_some_and(|next| next.bytes().all(|byte| byte.is_ascii_digit())) => "no",
            _ => word,
        };
        comparable.push(word);
    }
    comparable.join(" ")
}

type Rank = (bool, bool, u32, std::cmp::Reverse<u32>);

fn edition_marker(title: &str) -> bool {
    title.split_whitespace().any(|word| matches!(word,
        "live" | "remix" | "remaster" | "remastered" | "remasterise" | "cover" | "tribute"
            | "instrumental" | "karaoke" | "sped" | "slowed" | "acoustic" | "acoustique"
            | "edit" | "demo" | "reprise" | "mix" | "version" | "reaction" | "review"))
}

fn rank(
    media: &Media,
    title: &str,
    artists: &[String],
    duration: Option<f64>,
    from_music: bool,
) -> Option<Rank> {
    if media.is_playlist
        || !media.formats.iter().any(|format| format.audio)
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
    if !artist_credit && !channel_credit(&channel, artists) {
        return None;
    }
    let official = topic
        || vevo
        || (from_music && artist_credit)
        || (media.music.verified_channel && channel == *primary);
    let same_title = matches_title(&media.title, title, artists);
    let structured_match = !same_title
        && official
        && artist_credit
        && duration.is_some()
        && !edition_marker(&normalize(&media.title))
        && !edition_marker(title)
        && media.music.track.as_deref()
            .is_some_and(|track| matches_title(track, title, artists));
    if !same_title && !structured_match {
        return None;
    }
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
    fn matches_reordered_guests_without_accepting_other_versions() {
        let artists = artist_names("Sniper, Haroun, 113, Diam's, L’Skadrille, Sinik");
        let source = candidate(
            "Panam Hall Starz (feat. 113, Diam's, Haroun, Sinik, Skadrille)",
            "Sniper - Topic", 468,
        );
        assert!(rank(&source, "panam hall starz", &artists, Some(468.0), true).is_some());
        assert!(!matches_title("Panam Hall Starz feat. Autre artiste", "panam hall starz", &artists));
        assert!(!matches_title("Panam Hall Starz feat. Haroun (Remix)", "panam hall starz", &artists));
    }

    #[test]
    fn keeps_spelling_and_edition_in_the_search() {
        let track = CatalogTrack {
            title: "Óλά Καλά".into(),
            artist: Some("Artiste".into()),
            duration: Some(200.0),
            url: String::new(),
        };
        assert_eq!(search_query(&track, &normalize(&track.title), &artist_names("Artiste")), "Óλά Καλά Artiste");
        let artists = artist_names("Artiste");
        assert!(matches_title("Le cactus de Sibérie (Remastered)", "le cactus de siberie remasterise", &artists));
        assert!(!matches_title("Hypnotize (2007 Remastered)", "hypnotize 2014 remaster", &artists));
        assert!(!matches_title("Hypnotize", "hypnotize 2014 remaster", &artists));
        assert!(matches_title("Ballade n° 4 in F Minor Op. 52", "ballade no 4 in f minor op 52", &artists));
    }

    #[test]
    fn verifies_structured_credits_from_an_official_source_without_matching_other_versions() {
        let artists = artist_names("Nekfeu");
        let mut source = candidate("Nekfeu — extrait de l’album", "Nekfeu - Topic", 215);
        source.music.track = Some("Les étoiles vagabondes".into());
        source.music.artist = Some("Nekfeu".into());
        let titles = ordered_candidates(&[PlaylistEntry {
            id: "official".into(), url: source.url.clone(), title: source.title.clone(),
            duration: Some(215.0), creator: source.music.channel.clone(), media_key: None,
        }], "les etoiles vagabondes", &artists, Some(215.0)).len();
        assert_eq!(titles, 1);
        assert!(rank(&source, "les etoiles vagabondes", &artists, Some(215.0), false).is_some());
        assert!(rank(&source, "les etoiles vagabondes", &artists, Some(195.0), false).is_none());
        source.title = "Les étoiles vagabondes (Live à Paris)".into();
        assert!(rank(&source, "les etoiles vagabondes", &artists, Some(215.0), false).is_none());
        source.title = "Vidéo complète".into();
        source.music.channel = Some("Chaîne indépendante".into());
        assert!(rank(&source, "les etoiles vagabondes", &artists, Some(215.0), false).is_none());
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
