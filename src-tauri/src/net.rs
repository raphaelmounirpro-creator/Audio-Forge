//! HTTPS client of the internal extractors.
//!
//! WinHTTP sends every request through the CONNECT broker, which refuses
//! non-public addresses. Redirects are followed here, one checked hop at a
//! time, against the hosts allowed by the calling extractor.
use crate::{
    error::{AppError, Result},
    process,
    proxy::NetworkBroker,
    security::domain_matches,
};
use serde_json::Value;
use std::{
    ffi::c_void,
    fs::OpenOptions,
    io::{ErrorKind, Seek, Write},
    marker::PhantomData,
    path::Path,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use tokio::sync::watch;
use url::Url;
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER},
    Networking::WinHttp::*,
};

const USER_AGENT: &str =
    "AudioForge/0.1 (+https://github.com/raphaelmounirpro-creator/Audio-Forge)";
pub(crate) const DOWNLOAD_LIMIT: u64 = 20 * 1024 * 1024 * 1024;
const JSON_LIMIT: usize = 16 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
/// Interrupted transfers resume with a byte range this many times.
const RESUME_ATTEMPTS: usize = 3;

/// Base domains an extractor may contact, subdomains included.
pub(crate) type Hosts = &'static [&'static str];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Progress {
    pub bytes: u64,
    pub total: Option<u64>,
    pub speed: f64,
    pub eta: Option<f64>,
}

/// Runs blocking network work off the async runtime. Cancellation and the
/// time limit close the broker, which unblocks WinHTTP, then wait for the
/// worker so the caller can safely clean its files.
pub(crate) async fn run<T: Send + 'static>(
    cancel: &mut watch::Receiver<bool>,
    limit: Duration,
    operation: impl FnOnce(&Client) -> Result<T> + Send + 'static,
    mut on_progress: impl FnMut(Progress) + Send,
) -> Result<T> {
    if *cancel.borrow() {
        return Err(process::cancelled());
    }
    let broker = NetworkBroker::start().await?;
    let proxy = broker.address.trim_start_matches("http://").to_owned();
    let worker_cancel = cancel.clone();
    let (sender, mut updates) = watch::channel(None);
    let mut worker = tokio::task::spawn_blocking(move || {
        operation(&Client::new(&proxy, worker_cancel, sender)?)
    });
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
    drop(broker);
    let _ = worker.await;
    Err(interrupted)
}

pub(crate) fn network(message: &str) -> AppError {
    AppError::new("NETWORK_ERROR", message)
}

/// HTTPS on the default port, without credentials, on an allowed host.
pub(crate) fn allowed(url: &Url, hosts: Hosts) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none_or(|port| port == 443)
        && url
            .host_str()
            .is_some_and(|host| hosts.iter().any(|base| domain_matches(host, base)))
}

fn status_error(status: u32) -> AppError {
    match status {
        401 | 403 => AppError::new("MEDIA_UNAVAILABLE", "L’accès à ce média est refusé."),
        404 | 410 => AppError::new(
            "MEDIA_UNAVAILABLE",
            "Ce média est introuvable ou n’est plus public.",
        ),
        429 => network("Le site limite temporairement les demandes. Réessayez plus tard."),
        _ => network(&format!("Le site a répondu avec le statut HTTP {status}.")),
    }
}

pub(crate) struct Client {
    session: Handle,
    cancel: watch::Receiver<bool>,
    progress: watch::Sender<Option<Progress>>,
}

impl Client {
    fn new(
        proxy: &str,
        cancel: watch::Receiver<bool>,
        progress: watch::Sender<Option<Progress>>,
    ) -> Result<Self> {
        let proxy = wide(proxy);
        let agent = wide(USER_AGENT);
        // The strings are null-terminated and outlive the synchronous call.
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
        Ok(Self {
            session,
            cancel,
            progress,
        })
    }

    pub(crate) fn check_cancel(&self) -> Result<()> {
        if *self.cancel.borrow() {
            Err(process::cancelled())
        } else {
            Ok(())
        }
    }

    /// Sends one request without following redirects.
    fn send(&self, url: &Url, method: &str, headers: &str) -> Result<Response<'_>> {
        self.check_cancel()?;
        let host = wide(url.host_str().unwrap_or_default());
        let mut target = url.path().to_owned();
        if let Some(query) = url.query() {
            target.push('?');
            target.push_str(query);
        }
        let target = wide(&target);
        let method = wide(method);
        let headers = wide(headers);
        let connection = Handle::new(
            unsafe { WinHttpConnect(self.session.0, host.as_ptr(), 443, 0) },
            "Connexion au site impossible.",
        )?;
        // The url crate already percent-encodes the target, so WinHTTP must not.
        let request = Handle::new(
            unsafe {
                WinHttpOpenRequest(
                    connection.0,
                    method.as_ptr(),
                    target.as_ptr(),
                    null(),
                    null(),
                    null(),
                    WINHTTP_FLAG_SECURE | WINHTTP_FLAG_ESCAPE_DISABLE,
                )
            },
            "Requête HTTPS impossible.",
        )?;
        request.set(
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION,
        )?;
        request.set(WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE, 64 * 1024)?;
        let header_length = (headers.len() - 1) as u32;
        let header_pointer = if header_length == 0 {
            null()
        } else {
            headers.as_ptr()
        };
        if unsafe {
            WinHttpSendRequest(request.0, header_pointer, header_length, null(), 0, 0, 0)
        } == 0
            || unsafe { WinHttpReceiveResponse(request.0, null_mut()) } == 0
        {
            self.check_cancel()?;
            return Err(network("Le site n’a pas répondu à la demande HTTPS."));
        }
        let mut status = 0u32;
        let mut size = 4;
        if unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut size,
                null_mut(),
            )
        } == 0
        {
            return Err(network("Le statut HTTP de la réponse est absent."));
        }
        let response = Response {
            request,
            _connection: connection,
            status,
            _client: PhantomData,
        };
        if response
            .header("Content-Encoding")?
            .is_some_and(|encoding| !encoding.trim().eq_ignore_ascii_case("identity"))
        {
            return Err(network("Le site a envoyé une réponse compressée inattendue."));
        }
        Ok(response)
    }

    /// Follows redirects while every hop stays on an allowed host.
    pub(crate) fn request(
        &self,
        url: &Url,
        method: &str,
        hosts: Hosts,
        headers: &str,
    ) -> Result<Response<'_>> {
        let mut current = url.clone();
        for _ in 0..=MAX_REDIRECTS {
            if !allowed(&current, hosts) {
                return Err(AppError::new(
                    "UNSUPPORTED_URL",
                    "Le site a redirigé vers une adresse non autorisée.",
                ));
            }
            let response = self.send(&current, method, headers)?;
            if !matches!(response.status, 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            let location = response
                .header("Location")?
                .ok_or_else(|| network("Une redirection du site est incomplète."))?;
            current = current
                .join(location.trim())
                .map_err(|_| network("Une redirection du site est invalide."))?;
            current.set_fragment(None);
        }
        Err(network("Le site a effectué trop de redirections."))
    }

    pub(crate) fn json(&self, url: &Url, hosts: Hosts) -> Result<Value> {
        let body = self.read(url, hosts, "application/json", JSON_LIMIT)?;
        serde_json::from_slice(&body).map_err(|_| network("La réponse du site est illisible."))
    }

    pub(crate) fn read(&self, url: &Url, hosts: Hosts, accept: &str, limit: usize) -> Result<Vec<u8>> {
        let response = self.request(url, "GET", hosts, &format!("Accept: {accept}\r\n"))?;
        if response.status != 200 {
            return Err(status_error(response.status));
        }
        response.body(limit)
    }

    /// Small image such as a video thumbnail, whatever its announced type:
    /// the caller checks its first bytes.
    pub(crate) fn image(&self, url: &Url, hosts: Hosts, limit: usize) -> Result<Vec<u8>> {
        let response = self.request(
            url,
            "GET",
            hosts,
            "Accept: image/jpeg, image/png, image/webp\r\n",
        )?;
        if response.status != 200 {
            return Err(status_error(response.status));
        }
        response.body(limit)
    }

    /// Checks that a media file answers, without transferring its content.
    pub(crate) fn head(&self, url: &Url, hosts: Hosts) -> Result<Response<'_>> {
        let response = self.request(url, "HEAD", hosts, "")?;
        if response.status != 200 {
            return Err(status_error(response.status));
        }
        Ok(response)
    }

    /// Saves a media file to a new path, resuming interrupted transfers with
    /// a byte range when the server supports it. Removes the file on failure.
    pub(crate) fn save(
        &self,
        url: &Url,
        hosts: Hosts,
        path: &Path,
        accept: &dyn Fn(&str) -> bool,
        expected: Option<u64>,
    ) -> Result<u64> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|err| {
                if err.kind() == ErrorKind::AlreadyExists {
                    AppError::new("FILE_EXISTS", "La destination de téléchargement existe déjà.")
                } else {
                    err.into()
                }
            })?;
        let result = self.transfer(url, hosts, &mut file, accept, expected);
        drop(file);
        if result.is_err() {
            let _ = std::fs::remove_file(path);
        }
        result
    }

    fn transfer(
        &self,
        url: &Url,
        hosts: Hosts,
        file: &mut std::fs::File,
        accept: &dyn Fn(&str) -> bool,
        expected: Option<u64>,
    ) -> Result<u64> {
        let start = Instant::now();
        let mut last = start;
        let mut block = vec![0u8; 64 * 1024];
        let mut written = 0u64;
        let mut total = expected;
        let mut validator: Option<String> = None;
        let mut resumable = false;
        let mut failures = 0;
        loop {
            let mut headers = String::new();
            if written > 0 {
                headers = format!("Range: bytes={written}-\r\n");
                if let Some(value) = &validator {
                    headers.push_str(&format!("If-Range: {value}\r\n"));
                }
            }
            let response = match self.request(url, "GET", hosts, &headers) {
                Ok(response) => response,
                Err(err) if written > 0 && failures < RESUME_ATTEMPTS && err.code == "NETWORK_ERROR" => {
                    failures += 1;
                    continue;
                }
                Err(err) => return Err(err),
            };
            match response.status {
                200 => {
                    // First request, or a server that ignored the range or
                    // reports a changed file: start over from the beginning.
                    if written > 0 {
                        file.set_len(0)?;
                        file.rewind()?;
                        written = 0;
                    }
                    let mime = response.header("Content-Type")?.unwrap_or_default();
                    if !accept(&mime) {
                        return Err(AppError::new(
                            "INVALID_MEDIA",
                            "Le site n’a pas renvoyé un fichier multimédia.",
                        ));
                    }
                    let length = response.length()?;
                    if length.is_some_and(|size| size == 0 || size > DOWNLOAD_LIMIT)
                        || expected.zip(length).is_some_and(|(want, got)| want != got)
                    {
                        return Err(AppError::new(
                            "DOWNLOAD_LIMIT",
                            "La taille du fichier annoncée par le site est incohérente ou dépasse 20 Gio.",
                        ));
                    }
                    total = length.or(expected);
                    validator = response.validator()?;
                    resumable = total.is_some()
                        && response
                            .header("Accept-Ranges")?
                            .is_some_and(|value| value.trim().eq_ignore_ascii_case("bytes"));
                }
                206 if written > 0 => {
                    let range = response.header("Content-Range")?.unwrap_or_default();
                    if content_range(&range) != Some((written, total)) {
                        return Err(network("La reprise du transfert est incohérente."));
                    }
                }
                status => return Err(status_error(status)),
            }
            loop {
                self.check_cancel()?;
                let size = match response.read(&mut block) {
                    Ok(size) => size,
                    Err(err) => {
                        self.check_cancel()?;
                        if resumable && failures < RESUME_ATTEMPTS {
                            failures += 1;
                            break;
                        }
                        return Err(err);
                    }
                };
                if size == 0 {
                    if total.is_some_and(|expected| written != expected) {
                        if resumable && failures < RESUME_ATTEMPTS {
                            failures += 1;
                            break;
                        }
                        return Err(network("Le transfert est incomplet."));
                    }
                    if written == 0 {
                        return Err(network("Le site a envoyé un fichier vide."));
                    }
                    file.flush()?;
                    self.check_cancel()?;
                    return Ok(written);
                }
                written += size as u64;
                if written > total.unwrap_or(DOWNLOAD_LIMIT) {
                    return Err(AppError::new(
                        "DOWNLOAD_LIMIT",
                        "Le téléchargement dépasse la taille autorisée.",
                    ));
                }
                file.write_all(&block[..size])?;
                if last.elapsed() >= Duration::from_millis(200) || Some(written) == total {
                    last = Instant::now();
                    let speed = written as f64 / start.elapsed().as_secs_f64().max(0.001);
                    self.progress.send_replace(Some(Progress {
                        bytes: written,
                        total,
                        speed,
                        eta: total.map(|size| size.saturating_sub(written) as f64 / speed),
                    }));
                }
            }
        }
    }
}

/// Parses `bytes START-END/TOTAL` into the start offset and the total size.
fn content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let (range, total) = value.trim().strip_prefix("bytes ")?.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let (start, end): (u64, u64) = (start.parse().ok()?, end.parse().ok()?);
    let total = (total != "*").then(|| total.parse().ok()).flatten();
    (end >= start && total.is_none_or(|size| end < size)).then_some((start, total))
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

/// A response whose handles close before the session of its client.
pub(crate) struct Response<'a> {
    request: Handle,
    _connection: Handle,
    pub(crate) status: u32,
    _client: PhantomData<&'a Client>,
}

impl Response<'_> {
    pub(crate) fn header(&self, name: &str) -> Result<Option<String>> {
        let name = wide(name);
        let mut raw = vec![0u16; 512];
        loop {
            let mut size = (raw.len() * 2) as u32;
            // WinHTTP counts bytes and omits the final UTF-16 NUL from its result.
            if unsafe {
                WinHttpQueryHeaders(
                    self.request.0,
                    WINHTTP_QUERY_CUSTOM,
                    name.as_ptr(),
                    raw.as_mut_ptr().cast(),
                    &mut size,
                    null_mut(),
                )
            } != 0
            {
                return String::from_utf16(&raw[..size as usize / 2])
                    .map(Some)
                    .map_err(|_| network("Un en-tête HTTP est illisible."));
            }
            match unsafe { GetLastError() } {
                ERROR_WINHTTP_HEADER_NOT_FOUND => return Ok(None),
                ERROR_INSUFFICIENT_BUFFER if size <= 32 * 1024 => {
                    raw = vec![0u16; size as usize / 2 + 1];
                }
                _ => return Err(network("Un en-tête HTTP est invalide.")),
            }
        }
    }

    pub(crate) fn length(&self) -> Result<Option<u64>> {
        self.header("Content-Length")?
            .map(|size| size.trim().parse::<u64>())
            .transpose()
            .map_err(|_| network("La taille annoncée par le site est invalide."))
    }

    /// A strong entity tag or a date, usable with `If-Range`.
    fn validator(&self) -> Result<Option<String>> {
        Ok(self
            .header("ETag")?
            .filter(|tag| !tag.trim_start().starts_with("W/"))
            .or(self.header("Last-Modified")?)
            .filter(|value| !value.contains(['\r', '\n'])))
    }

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
            return Err(network("La connexion au site a été interrompue."));
        }
        Ok(size as usize)
    }

    pub(crate) fn body(&self, limit: usize) -> Result<Vec<u8>> {
        if self.length()?.is_some_and(|size| size > limit as u64) {
            return Err(network("La réponse du site est trop volumineuse."));
        }
        let mut body = Vec::new();
        let mut block = [0u8; 16 * 1024];
        loop {
            let size = self.read(&mut block)?;
            if size == 0 {
                return Ok(body);
            }
            if body.len() + size > limit {
                return Err(network("La réponse du site est trop volumineuse."));
            }
            body.extend_from_slice(&block[..size]);
        }
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects_stay_on_https_and_allowed_hosts() {
        const HOSTS: Hosts = &["archive.org"];
        for (url, expected) in [
            ("https://archive.org/download/a/b.mp3", true),
            ("https://ia800.us.archive.org/1/items/a/b.mp3", true),
            ("https://archive.org:443/x", true),
            ("http://archive.org/x", false),
            ("https://archive.org.evil.test/x", false),
            ("https://user@archive.org/x", false),
            ("https://archive.org:8443/x", false),
            ("https://127.0.0.1/x", false),
        ] {
            assert_eq!(allowed(&Url::parse(url).unwrap(), HOSTS), expected, "{url}");
        }
    }

    #[test]
    fn content_range_requires_a_coherent_resume_point() {
        assert_eq!(content_range("bytes 100-199/200"), Some((100, Some(200))));
        assert_eq!(content_range("bytes 100-199/*"), Some((100, None)));
        for value in ["bytes 100-99/200", "bytes 100-200/200", "items 1-2/3", "bytes x-1/2"] {
            assert_eq!(content_range(value), None, "{value}");
        }
    }
}
