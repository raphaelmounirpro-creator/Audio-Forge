use crate::{
    catalog::{clean_text, spotify_track_url, Catalog, CatalogTrack},
    error::{AppError, Result},
    proxy::NetworkBroker,
    security,
};
use serde::Deserialize;
use std::{collections::BTreeMap, time::Duration};
use tauri::{webview::NewWindowResponse, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::{
    sync::{oneshot, Mutex},
    time::{sleep, Instant},
};
use url::Url;
use webview2_com::{CoTaskMemPWSTR, ExecuteScriptCompletedHandler};

const SPOTIFY_HOSTS: &[&str] = &["spotify.com", "spotifycdn.com", "spotifycdn.net", "scdn.co"];
const READ_PLAYLIST: &str = include_str!("spotify_playlist.js");
const MAX_SPOTIFY_TRACKS: usize = 5_000;

#[derive(Default)]
pub(crate) struct SpotifyReader(Mutex<()>);

#[derive(Deserialize)]
struct Snapshot {
    count: usize,
    rows: Vec<TrackRow>,
}

#[derive(Deserialize)]
struct TrackRow {
    position: usize,
    path: Option<String>,
    title: Option<String>,
    artists: Option<String>,
    seconds: Option<f64>,
}

impl TrackRow {
    fn track(self) -> Option<CatalogTrack> {
        Some(CatalogTrack {
            url: spotify_track_url(self.path.as_deref()?)?,
            title: clean_text(self.title.as_deref()?)?,
            artist: self.artists.as_deref().and_then(clean_text),
            duration: self.seconds.filter(|value| (1.0..=36000.0).contains(value)),
        })
    }
}

struct Browser(WebviewWindow);
struct PublicPlaylist {
    total: usize,
    tracks: Vec<CatalogTrack>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.0.destroy();
    }
}

fn unavailable() -> AppError {
    AppError::new(
        "SPOTIFY_PUBLIC_PLAYER",
        "Le lecteur public Spotify n’a pas rendu la liste complète.",
    )
}

fn navigation_allowed(target: &Url, playlist_path: &str) -> bool {
    target.scheme() == "https"
        && target.host_str() == Some("open.spotify.com")
        && target.port().is_none()
        && target.username().is_empty()
        && target.password().is_none()
        && (target.path() == playlist_path
            || target
                .path()
                .strip_prefix("/intl-")
                .and_then(|path| path.split_once('/'))
                .is_some_and(|(locale, path)| {
                    locale.len() == 2
                        && locale.bytes().all(|byte| byte.is_ascii_lowercase())
                        && playlist_path.strip_prefix('/') == Some(path)
                }))
}

impl SpotifyReader {
    pub(crate) async fn complete(&self, app: &tauri::AppHandle, catalog: &mut Catalog) {
        if !catalog.partial
            || !catalog
                .url
                .starts_with("https://open.spotify.com/playlist/")
        {
            return;
        }
        let Ok(_active) = self.0.try_lock() else {
            return;
        };
        if let Ok(playlist) = read_public_playlist(app, &catalog.url, catalog.total_tracks).await {
            if playlist.tracks.len() >= catalog.tracks.len() {
                let total = catalog.total_tracks.unwrap_or(0).max(playlist.total);
                catalog.total_tracks = Some(total);
                catalog.partial = playlist.tracks.len() < total;
                catalog.tracks = playlist.tracks;
            }
        }
    }
}

async fn read_public_playlist(
    app: &tauri::AppHandle,
    url: &str,
    expected: Option<usize>,
) -> Result<PublicPlaylist> {
    if expected.is_some_and(|count| !(1..=MAX_SPOTIFY_TRACKS).contains(&count)) {
        return Err(unavailable());
    }
    let url = security::parse_public_https(url)?;
    let path = url.path().to_owned();
    if !path.starts_with("/playlist/") || !navigation_allowed(&url, &path) {
        return Err(unavailable());
    }
    let broker = NetworkBroker::start_with_hosts(SPOTIFY_HOSTS).await?;
    let profile = tempfile::tempdir().map_err(AppError::internal)?;
    // Chromium normally bypasses proxies for loopback. Route those requests through
    // the same deny-by-default broker, too.
    let browser_args = format!(
        "--proxy-server={} --proxy-bypass-list=<-loopback> --disable-quic --disable-background-timer-throttling --disable-renderer-backgrounding",
        broker.address,
    );
    let browser = Browser(
        WebviewWindowBuilder::new(
            app,
            format!("spotify-{}", uuid::Uuid::new_v4()),
            WebviewUrl::External(url),
        )
        .data_directory(profile.path().to_owned())
        .additional_browser_args(&browser_args)
        .incognito(true)
        .inner_size(1280.0, 950.0)
        .focused(false)
        .visible(false)
        .skip_taskbar(true)
        .devtools(false)
        .on_navigation(move |url| navigation_allowed(url, &path))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .build()
        .map_err(AppError::internal)?,
    );
    let result = read_rows(&browser.0, expected).await;
    #[cfg(all(test, feature = "native-media-tests"))]
    if result.is_err() {
        let state = execute_script(&browser.0, r#"({address: location.origin + location.pathname, state: document.readyState, title: document.title, count: document.querySelector('[data-testid="playlist-tracklist"]')?.getAttribute("aria-rowcount"), rows: document.querySelectorAll('[data-testid="tracklist-row"]').length, viewport: [innerWidth, innerHeight], resources: performance.getEntriesByType("resource").length, status: document.body?.innerText.slice(0, 170)})"#).await;
        eprintln!("État du lecteur public : {:?}", state);
    }
    result
}

async fn read_rows(window: &WebviewWindow, expected: Option<usize>) -> Result<PublicPlaylist> {
    let mut tracks = BTreeMap::new();
    let start = Instant::now();
    let mut last_progress = start;
    let mut total = None;
    let scroll = format!("{}(null)", READ_PLAYLIST.trim_end());
    let rewind = format!("{}(0)", READ_PLAYLIST.trim_end());
    let mut at_end = false;
    while start.elapsed() < playlist_time_limit(total.or(expected))
        && last_progress.elapsed() < Duration::from_secs(if tracks.is_empty() { 28 } else { 14 })
    {
        let target = total
            .filter(|_| at_end)
            .and_then(|count| (1..=count).find(|position| !tracks.contains_key(position)));
        let repair = target.map(|position| format!("{}({position})", READ_PLAYLIST.trim_end()));
        if let Some(snapshot) = evaluate(window, repair.as_deref().unwrap_or(&scroll)).await? {
            if !(1..=MAX_SPOTIFY_TRACKS).contains(&snapshot.count) {
                return Err(unavailable());
            }
            if total.is_some_and(|count| count != snapshot.count) {
                tracks.clear();
                total = Some(snapshot.count);
                at_end = false;
                // Spotify can remove unavailable rows after the initial render.
                execute_script(window, &rewind).await?;
                sleep(Duration::from_millis(300)).await;
                continue;
            }
            total = Some(snapshot.count);
            let before = tracks.len();
            for row in snapshot.rows.into_iter().take(256) {
                let position = row.position;
                at_end |= position == snapshot.count;
                if (1..=snapshot.count).contains(&position) {
                    let slot = tracks.entry(position).or_insert(None);
                    if let Some(track) = row.track() {
                        *slot = Some(track);
                    }
                }
            }
            if tracks.len() == snapshot.count {
                break;
            }
            if tracks.len() > before {
                last_progress = Instant::now();
            }
        }
        sleep(Duration::from_millis(300)).await;
    }
    let total = total.ok_or_else(unavailable)?;
    let tracks: Vec<_> = tracks.into_values().flatten().collect();
    if tracks.is_empty() {
        return Err(unavailable());
    }
    Ok(PublicPlaylist { total, tracks })
}

fn playlist_time_limit(total: Option<usize>) -> Duration {
    Duration::from_secs(30 + (total.unwrap_or(MAX_SPOTIFY_TRACKS) as u64).div_ceil(8))
}

async fn evaluate(window: &WebviewWindow, script: &str) -> Result<Option<Snapshot>> {
    let json = execute_script(window, script).await?;
    if json.len() > 256 * 1024 {
        return Err(unavailable());
    }
    serde_json::from_str(&json).map_err(|_| unavailable())
}

async fn execute_script(window: &WebviewWindow, script: &str) -> Result<String> {
    let (sender, receiver) = oneshot::channel();
    let script = script.to_owned();
    window
        .with_webview(move |platform| {
            let _ = (|| unsafe {
                let webview = platform.controller().CoreWebView2()?;
                webview.Settings()?.SetIsWebMessageEnabled(false)?;
                let script = CoTaskMemPWSTR::from(script.as_str());
                let callback =
                    ExecuteScriptCompletedHandler::create(Box::new(move |status, json| {
                        let _ = sender.send(status.map(|()| json));
                        Ok(())
                    }));
                webview.ExecuteScript(*script.as_ref().as_pcwstr(), &callback)
            })();
        })
        .map_err(AppError::internal)?;
    tokio::time::timeout(Duration::from_secs(4), receiver)
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_navigates_outside_the_requested_public_playlist() {
        let path = "/playlist/37i9dQZF1DXcBWIGoYBM5M";
        assert!(navigation_allowed(
            &Url::parse(&format!("https://open.spotify.com{path}")).unwrap(),
            path
        ));
        for prefix in [
            "http://open.spotify.com",
            "https://open.spotify.com.evil.example",
            "https://user@open.spotify.com",
        ] {
            assert!(!navigation_allowed(
                &Url::parse(&format!("{prefix}{path}")).unwrap(),
                path
            ));
        }
    }

    #[test]
    #[cfg(feature = "native-media-tests")]
    #[ignore = "ouvre le lecteur Spotify public dans un profil WebView2 temporaire"]
    fn network_reads_all_spotify_rows_without_a_session() {
        use tauri::Manager;
        let url = std::env::var("AUDIOFORGE_SPOTIFY_TEST_PLAYLIST").unwrap();
        let expected = std::env::var("AUDIOFORGE_SPOTIFY_TEST_TOTAL")
            .unwrap()
            .parse()
            .unwrap();
        let minimum = std::env::var("AUDIOFORGE_SPOTIFY_TEST_MINIMUM")
            .ok()
            .map_or(expected, |count| count.parse().unwrap());
        let (send, receive) = std::sync::mpsc::channel();
        let mut context = tauri::generate_context!();
        context.config_mut().app.windows.clear();
        tauri::Builder::default()
            .any_thread()
            .setup(move |app| {
                let app = app.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    let result = read_public_playlist(&app, &url, Some(expected)).await;
                    let _ = send.send(result);
                    app.exit(0);
                });
                Ok(())
            })
            .build(context)
            .unwrap()
            .run_return(|_, _| {});
        let tracks = receive
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        assert!(
            tracks.tracks.len() >= minimum,
            "{} titres lisibles sur {}.",
            tracks.tracks.len(),
            tracks.total
        );
        if minimum == expected {
            assert_eq!(tracks.tracks.len(), tracks.total);
        }
        assert!(tracks.tracks.first().unwrap().duration.is_some());
        eprintln!(
            "{} titres lus sur {} dans le lecteur public Spotify.",
            tracks.tracks.len(),
            tracks.total
        );
    }
}
