use crate::{
    domain::{Media, MediaFormat},
    error::{AppError, Result},
    process,
    proxy::NetworkBroker,
};
use std::{
    ffi::c_void,
    fs::OpenOptions,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use tokio::sync::watch;
use url::Url;
use windows_sys::Win32::{Foundation::GetLastError, Networking::WinHttp::*};

const HOST: &str = "upload.wikimedia.org";
const USER_AGENT: &str =
    "AudioForge/0.1 (+https://github.com/raphaelmounirpro-creator/Audio-Forge)";
const LIMIT: u64 = 20 * 1024 * 1024 * 1024;
pub(crate) const UNSUPPORTED: &str = "DIRECT_MEDIA_UNSUPPORTED";

pub(crate) struct Asset {
    path: String,
    title: String,
    ext: &'static str,
}

impl Asset {
    pub(crate) fn from_url(url: &Url) -> Option<Self> {
        if url.host_str() != Some(HOST)
            || url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return None;
        }
        let path = url.path();
        let mut parts = path.strip_prefix("/wikipedia/commons/")?.split('/');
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
        let decoded = decode_name(filename)?;
        let (name, ext) = decoded.rsplit_once('.')?;
        let ext = ["webm", "mp4", "mp3", "m4a", "wav", "flac", "ogg", "opus"]
            .into_iter()
            .find(|known| *known == ext)?;
        if name.trim().is_empty() || name.chars().count() > 255 {
            return None;
        }
        Some(Self {
            path: path.into(),
            title: name.into(),
            ext,
        })
    }

    fn matches_mime(&self, mime: &str) -> bool {
        let mime = mime
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let types: &[&str] = match self.ext {
            "webm" => &["video/webm", "audio/webm"],
            "mp4" => &["video/mp4", "audio/mp4"],
            "mp3" => &["audio/mpeg", "audio/mp3"],
            "m4a" => &["audio/mp4", "audio/m4a", "audio/x-m4a"],
            "wav" => &["audio/wav", "audio/x-wav", "audio/wave", "audio/vnd.wave"],
            "flac" => &["audio/flac", "audio/x-flac"],
            "ogg" => &["audio/ogg", "video/ogg", "application/ogg"],
            "opus" => &["audio/opus", "audio/ogg", "application/ogg"],
            _ => &[],
        };
        types.contains(&mime.as_str())
    }
}

fn decode_name(encoded: &str) -> Option<String> {
    let mut iter = encoded.bytes();
    let mut bytes = Vec::with_capacity(encoded.len());
    while let Some(byte) = iter.next() {
        let decoded = if byte == b'%' {
            let hi = char::from(iter.next()?).to_digit(16)?;
            let lo = char::from(iter.next()?).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            byte
        };
        bytes.push(decoded);
    }
    let name = String::from_utf8(bytes).ok()?;
    (!name.chars().any(|c| c.is_control() || "/\\?#%".contains(c))).then_some(name)
}

pub(crate) async fn analyze(
    asset: Asset,
    url: &str,
    cancel: &mut watch::Receiver<bool>,
) -> Result<Media> {
    let media = run(
        cancel,
        Duration::from_secs(120),
        move |proxy, _, _| {
            let _response = open_response(&asset, "HEAD", &proxy)?;
            Ok((asset.title, asset.ext))
        },
        |_| {},
    )
    .await?;
    let (title, ext) = media;
    Ok(Media {
        id: title.clone(),
        title,
        url: url.into(),
        creator: None,
        duration: None,
        formats: vec![MediaFormat {
            id: ext.into(),
            ext: ext.into(),
            height: None,
            audio: false,
            video: false,
        }],
        entries: Vec::new(),
        is_playlist: false,
        media_key: None, // Keep the exact-URL identity used by the generic extractor.
        next_start: None,
    })
}

pub(crate) async fn download(
    asset: Asset,
    work: &Path,
    cancel: &mut watch::Receiver<bool>,
    mut on_line: impl FnMut(&str) + Send,
) -> Result<PathBuf> {
    let root = std::fs::canonicalize(work)?;
    let path = root.join(format!("source.{}", asset.ext));
    let downloaded = run(
        cancel,
        Duration::from_secs(3600),
        move |proxy, cancel, progress| receive(asset, path, &proxy, &cancel, &progress),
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
    crate::security::safe_child(&root, &downloaded)
}

#[derive(Clone, Copy)]
struct Progress {
    bytes: u64,
    total: Option<u64>,
    speed: f64,
    eta: Option<f64>,
}

async fn run<T>(
    cancel: &mut watch::Receiver<bool>,
    limit: Duration,
    operation: impl FnOnce(String, watch::Receiver<bool>, watch::Sender<Option<Progress>>) -> Result<T>
        + Send
        + 'static,
    mut on_progress: impl FnMut(Progress) + Send,
) -> Result<T>
where
    T: Send + 'static,
{
    check_cancel(cancel)?;
    let broker = NetworkBroker::start().await?;
    let address = broker.address.trim_start_matches("http://").to_owned();
    let worker_cancel = cancel.clone();
    let (sender, mut updates) = watch::channel(None);
    let mut worker = tokio::task::spawn_blocking(move || operation(address, worker_cancel, sender));
    let mut progress_open = true;
    let deadline = tokio::time::sleep(limit);
    tokio::pin!(deadline);
    let interrupted = loop {
        tokio::select! {
            biased;
            _ = cancel.changed() => break process::cancelled(),
            _ = &mut deadline => break AppError::new("PROCESS_TIMEOUT", "Le transfert a dépassé le temps autorisé."),
            changed = updates.changed(), if progress_open => {
                progress_open = changed.is_ok();
                if progress_open {
                    if let Some(update) = *updates.borrow_and_update() {
                        on_progress(update);
                    }
                }
            }
            result = &mut worker => return result.map_err(AppError::internal)?,
        }
    };
    // Close the tunnel to unblock WinHTTP, then join before queue cleanup can touch the file.
    drop(broker);
    let _ = worker.await;
    Err(interrupted)
}

fn check_cancel(cancel: &watch::Receiver<bool>) -> Result<()> {
    if *cancel.borrow() {
        Err(process::cancelled())
    } else {
        Ok(())
    }
}

fn receive(
    asset: Asset,
    path: PathBuf,
    proxy: &str,
    cancel: &watch::Receiver<bool>,
    progress: &watch::Sender<Option<Progress>>,
) -> Result<PathBuf> {
    check_cancel(cancel)?;
    let response = open_response(&asset, "GET", proxy)?;
    check_cancel(cancel)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|err| {
            if err.kind() == ErrorKind::AlreadyExists {
                AppError::new(
                    "FILE_EXISTS",
                    "La destination de téléchargement existe déjà.",
                )
            } else {
                err.into()
            }
        })?;
    let result: Result<()> = (|| {
        let start = Instant::now();
        let mut last = start;
        let mut block = [0u8; 64 * 1024];
        let mut bytes = 0u64;
        loop {
            check_cancel(cancel)?;
            let size = response.read(&mut block)?;
            if size == 0 {
                break;
            }
            bytes += size as u64;
            if bytes > response.length.unwrap_or(LIMIT) {
                return Err(AppError::new(
                    "DOWNLOAD_LIMIT",
                    "Le téléchargement dépasse la taille autorisée.",
                ));
            }
            file.write_all(&block[..size])?;
            if last.elapsed() >= Duration::from_millis(200) || Some(bytes) == response.length {
                last = Instant::now();
                let speed = bytes as f64 / start.elapsed().as_secs_f64().max(0.001);
                let eta = response.length.map(|size| (size - bytes) as f64 / speed);
                progress.send_replace(Some(Progress {
                    bytes,
                    total: response.length,
                    speed,
                    eta,
                }));
            }
        }
        if bytes == 0 || response.length.is_some_and(|expected| bytes != expected) {
            return Err(network("Le transfert Wikimedia est incomplet."));
        }
        file.flush()?;
        check_cancel(cancel)
    })();
    drop(file);
    if result.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    result.map(|()| path)
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void, message: &str) -> Result<Self> {
        if raw.is_null() {
            Err(network(message))
        } else {
            Ok(Self(raw))
        }
    }

    fn set(&self, option: u32, value: u32) -> Result<()> {
        // This option takes a DWORD by value, copied by WinHTTP before returning.
        if unsafe { WinHttpSetOption(self.0, option, (&value as *const u32).cast(), 4) } == 0 {
            return Err(network("Configuration de la connexion Windows impossible."));
        }
        Ok(())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // Each non-null handle belongs to exactly one owner.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

struct Response {
    request: Handle,
    _connection: Handle,
    _session: Handle,
    length: Option<u64>,
}

impl Response {
    fn read(&self, buffer: &mut [u8]) -> Result<usize> {
        let mut size = 0;
        // The blocking call fills at most the supplied byte capacity.
        if unsafe {
            WinHttpReadData(
                self.request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut size,
            )
        } == 0
        {
            return Err(network("La connexion Wikimedia a été interrompue."));
        }
        Ok(size as usize)
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn open_response(asset: &Asset, method: &str, proxy: &str) -> Result<Response> {
    let proxy = wide(proxy);
    let agent = wide(USER_AGENT);
    let host = wide(HOST);
    let path = wide(&asset.path);
    let method = wide(method);
    // Handles and null-terminated strings are valid for each synchronous call.
    let session = Handle::new(
        unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_NAMED_PROXY,
                proxy.as_ptr(),
                null(),
                0,
            )
        },
        "Initialisation du client HTTPS Windows impossible.",
    )?;
    session.set(
        WINHTTP_OPTION_SECURE_PROTOCOLS,
        WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
    )?;
    if unsafe { WinHttpSetTimeouts(session.0, 10_000, 15_000, 20_000, 20_000) } == 0 {
        return Err(network("Configuration du délai HTTPS impossible."));
    }
    let connection = Handle::new(
        unsafe { WinHttpConnect(session.0, host.as_ptr(), 443, 0) },
        "Connexion Wikimedia impossible.",
    )?;
    let request = Handle::new(
        unsafe {
            WinHttpOpenRequest(
                connection.0,
                method.as_ptr(),
                path.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_ESCAPE_DISABLE,
            )
        },
        "Requête Wikimedia impossible.",
    )?;
    request.set(
        WINHTTP_OPTION_DISABLE_FEATURE,
        WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION,
    )?;
    request.set(WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE, 64 * 1024)?;
    if unsafe { WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) } == 0
        || unsafe { WinHttpReceiveResponse(request.0, null_mut()) } == 0
    {
        return Err(network("Wikimedia n’a pas répondu à la demande HTTPS."));
    }
    let mut status = 0u32;
    let mut status_size = 4;
    if unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut status_size,
            null_mut(),
        )
    } == 0
    {
        return Err(network("Le statut HTTP de Wikimedia est absent."));
    }
    if (300..400).contains(&status) || [405, 501].contains(&status) {
        return Err(unsupported());
    }
    if status != 200 {
        return Err(AppError::new(
            "NETWORK_ERROR",
            format!("Wikimedia a répondu avec le statut HTTP {status}."),
        ));
    }
    let mime = header(&request, WINHTTP_QUERY_CONTENT_TYPE)?.ok_or_else(unsupported)?;
    if !asset.matches_mime(&mime)
        || header(&request, WINHTTP_QUERY_CONTENT_ENCODING)?
            .is_some_and(|encoding| !encoding.eq_ignore_ascii_case("identity"))
    {
        return Err(unsupported());
    }
    let length = header(&request, WINHTTP_QUERY_CONTENT_LENGTH)?
        .map(|size| size.trim().parse::<u64>())
        .transpose()
        .map_err(|_| network("La taille annoncée par Wikimedia est invalide."))?;
    if length.is_some_and(|size| size == 0 || size > LIMIT) {
        return Err(AppError::new(
            "DOWNLOAD_LIMIT",
            "Le fichier est vide ou dépasse 20 Gio.",
        ));
    }
    Ok(Response {
        request,
        _connection: connection,
        _session: session,
        length,
    })
}

fn header(request: &Handle, query: u32) -> Result<Option<String>> {
    let mut raw = [0u16; 256];
    let mut size = (raw.len() * 2) as u32;
    // WinHTTP treats the length as bytes and omits the final UTF-16 NUL from its result.
    if unsafe {
        WinHttpQueryHeaders(
            request.0,
            query,
            null(),
            raw.as_mut_ptr().cast(),
            &mut size,
            null_mut(),
        )
    } == 0
    {
        if unsafe { GetLastError() } == ERROR_WINHTTP_HEADER_NOT_FOUND {
            return Ok(None);
        }
        return Err(network("Un en-tête HTTP Wikimedia est invalide."));
    }
    String::from_utf16(&raw[..size as usize / 2])
        .map(Some)
        .map_err(|_| network("Un en-tête HTTP Wikimedia est illisible."))
}

fn unsupported() -> AppError {
    AppError::new(
        UNSUPPORTED,
        "Ce lien Wikimedia utilise un transfert non pris en charge en mode direct.",
    )
}

fn network(message: &str) -> AppError {
    AppError::new("NETWORK_ERROR", message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_commons_uploads_use_the_native_transport() {
        let valid =
            Url::parse("https://upload.wikimedia.org/wikipedia/commons/3/38/Un_%C3%A9t%C3%A9.webm")
                .unwrap();
        let asset = Asset::from_url(&valid).unwrap();
        assert_eq!(asset.title, "Un_été");
        assert!(asset.matches_mime("video/webm"));
        assert!(!asset.matches_mime("text/html"));
        for url in [
            "http://upload.wikimedia.org/wikipedia/commons/3/38/test.webm",
            "https://upload.wikimedia.org.evil.invalid/wikipedia/commons/3/38/test.webm",
            "https://name@upload.wikimedia.org/wikipedia/commons/3/38/test.webm",
            "https://upload.wikimedia.org:444/wikipedia/commons/3/38/test.webm",
            "https://upload.wikimedia.org/wikipedia/commons/thumb/3/38/test.webm",
            "https://upload.wikimedia.org/wikipedia/commons/3/34/test.webm?token=x",
            "https://upload.wikimedia.org/wikipedia/commons/3/38/x%2Ftest.webm",
            "https://upload.wikimedia.org/wikipedia/commons/3/38/x%00test.webm",
        ] {
            assert!(
                Asset::from_url(&Url::parse(url).unwrap()).is_none(),
                "{url}"
            );
        }
    }
}
