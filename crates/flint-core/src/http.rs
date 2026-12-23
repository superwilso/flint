//! The one place Flint talks to the network.
//!
//! flint-core has no dependencies on purpose, and the standard library has no TLS — so this is not a
//! choice between crates, it is a choice between *whose* TLS. On Windows it is the system's:
//! WinHTTP, declared the way `flint-gui` declares `user32`, which means the proxy settings, the
//! certificate store and the TLS versions are the ones the machine is already configured with and
//! Flint owns none of them. Everywhere else — which in practice means development on Linux — it
//! shells out to `curl`, so the same code paths can be exercised without a Windows box.
//!
//! Scope is deliberately tiny: form-encoded POST and GET with short responses (Last.fm, and GitHub's
//! raw files for the palette shop), and one download to a file (`get_to_file`, for Moods' model). A
//! bigger client would only be more to get wrong.

use std::fmt;
use std::path::Path;

const AGENT: &str = concat!("flint/", env!("CARGO_PKG_VERSION"));

/// What came back. The status is kept because Last.fm answers 4xx WITH a useful XML body, so the
/// caller has to see both — throwing on status alone would discard the error message.
pub struct Response {
    pub status: u16,
    pub body: String,
}

#[derive(Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for Error {
    fn from(s: String) -> Self {
        Error(s)
    }
}

/// `application/x-www-form-urlencoded`, the RFC 3986 way: unreserved characters pass, a space is
/// `%20` and not `+` (Last.fm's signature is computed over the RAW values, so the encoding only has
/// to survive the round trip), everything else is percent-encoded from its UTF-8 bytes.
pub fn encode_form(fields: &[(String, String)]) -> String {
    let mut out = String::new();
    for (key, value) in fields {
        if !out.is_empty() {
            out.push('&');
        }
        out.push_str(&percent_encode(key));
        out.push('=');
        out.push_str(&percent_encode(value));
    }
    out
}

pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*byte as char),
            other => {
                out.push('%');
                out.push(char::from_digit(u32::from(other >> 4), 16).unwrap_or('0').to_ascii_uppercase());
                out.push(char::from_digit(u32::from(other & 0x0f), 16).unwrap_or('0').to_ascii_uppercase());
            }
        }
    }
    out
}

pub fn post_form(url: &str, fields: &[(String, String)]) -> Result<Response, Error> {
    let body = encode_form(fields);
    send(url, Some(&body))
}

/// A GET whose body is bytes, not text (a theme's picture or font): `(status, body)`.
pub fn get_bytes(url: &str) -> Result<(u16, Vec<u8>), Error> {
    send_bytes(url, None)
}

fn send(url: &str, body: Option<&str>) -> Result<Response, Error> {
    let (status, raw) = send_bytes(url, body)?;
    Ok(Response { status, body: String::from_utf8_lossy(&raw).into_owned() })
}

pub fn get_form(url: &str, fields: &[(String, String)]) -> Result<Response, Error> {
    let query = encode_form(fields);
    let full = if query.is_empty() { url.to_string() } else { format!("{url}?{query}") };
    send(&full, None)
}

/// Download `url` into `target`: https only (redirects too), at most `size` bytes, no overall time
/// limit but given up after 30 s without data. It is written to disk as it arrives, under
/// `<target>.part`, and gets its real name only once `check` passes; every failure and cancel
/// removes it. `progress` is `(done, size)`.
pub fn get_to_file(
    url: &str,
    target: &Path,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &dyn Fn() -> bool,
    check: &dyn Fn(&Path) -> Result<(), String>,
) -> Result<(), Error> {
    split_url(url)?;
    fetch_to_file(url, target, size, progress, cancel, check)
}

/// [`get_to_file`] without the https check, which the tests' local server cannot pass.
fn fetch_to_file(
    url: &str,
    target: &Path,
    size: u64,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &dyn Fn() -> bool,
    check: &dyn Fn(&Path) -> Result<(), String>,
) -> Result<(), Error> {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let part = target.with_file_name(name);
    let io = |e: std::io::Error| Error(format!("{}: {e}", part.display()));
    // What a killed run left behind.
    match std::fs::remove_file(&part) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(e)),
        _ => {}
    }
    let done = download(url, &part, size, progress, cancel)
        .and_then(|()| check(&part).map_err(Error))
        .and_then(|()| std::fs::rename(&part, target).map_err(io));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

fn too_big(size: u64) -> Error {
    Error(format!("the download is larger than the {size} bytes expected, so it was stopped"))
}

fn cancelled() -> Error {
    Error("Cancelled".into())
}

#[cfg(windows)]
use windows_impl::download;

#[cfg(not(windows))]
use curl_impl::download;

/// `https://host/path` → (host, path). Only https, for every endpoint (Last.fm, and GitHub for the
/// shared palettes): a plain-http fallback would send a session key in clear.
fn split_url(url: &str) -> Result<(String, String), Error> {
    let rest = url.strip_prefix("https://").ok_or_else(|| Error(format!("{url}: only https URLs are supported")))?;
    match rest.find('/') {
        Some(cut) => Ok((rest[..cut].to_string(), rest[cut..].to_string())),
        None => Ok((rest.to_string(), "/".to_string())),
    }
}

#[cfg(windows)]
fn send_bytes(url: &str, body: Option<&str>) -> Result<(u16, Vec<u8>), Error> {
    windows_impl::send(url, body)
}

#[cfg(not(windows))]
fn send_bytes(url: &str, body: Option<&str>) -> Result<(u16, Vec<u8>), Error> {
    curl_impl::send(url, body)
}

// ── Windows: the system's own HTTP stack ───────────────────────────────────────────────────────

#[cfg(windows)]
mod windows_impl {
    use super::{cancelled, split_url, too_big, Error, AGENT};
    use std::ffi::c_void;
    use std::io::Write;
    use std::path::Path;

    type Handle = *mut c_void;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> Handle;
        fn WinHttpConnect(session: Handle, host: *const u16, port: u16, reserved: u32) -> Handle;
        fn WinHttpOpenRequest(
            connect: Handle,
            verb: *const u16,
            object: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept_types: *const *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpSendRequest(
            request: Handle,
            headers: *const u16,
            headers_len: u32,
            optional: *const c_void,
            optional_len: u32,
            total_len: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: Handle, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: Handle,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            buffer_len: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpQueryDataAvailable(request: Handle, available: *mut u32) -> i32;
        fn WinHttpReadData(request: Handle, buffer: *mut c_void, to_read: u32, read: *mut u32) -> i32;
        fn WinHttpCloseHandle(handle: Handle) -> i32;
        fn WinHttpSetTimeouts(handle: Handle, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }

    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Every handle this module opens, closed in reverse order however the function leaves.
    struct Owned(Handle);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    /// One session for the whole process, opened on first use and never closed. WinHTTP keeps a
    /// finished connection alive per session, so the palette shop's files (up to 200) share a TLS
    /// connection instead of a handshake each (audit E11). Session handles are thread-safe.
    fn session() -> Result<Handle, Error> {
        static SESSION: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
        let mut held = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if *held == 0 {
            let agent = wide(AGENT);
            unsafe {
                let h = WinHttpOpen(
                    agent.as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                );
                if h.is_null() {
                    return Err(Error(format!("could not start WinHTTP (error {})", GetLastError())));
                }
                // 30 s each, the same figure the Python tool used: long enough for a slow link,
                // short enough that a dead network does not look like a hang. Each is per step, so
                // a long download that keeps arriving is not cut off.
                WinHttpSetTimeouts(h, 30_000, 30_000, 30_000, 30_000);
                *held = h as usize;
            }
        }
        Ok(*held as Handle)
    }

    /// A request that has been answered: the handles (dropped request first) and the status.
    struct Answer {
        request: Owned,
        _connect: Owned,
        status: u16,
    }

    fn open(host: &str, port: u16, path: &str, secure: bool, body: Option<&str>) -> Result<Answer, Error> {
        let host_w = wide(host);
        let path_w = wide(path);
        let verb = wide(if body.is_some() { "POST" } else { "GET" });
        let session = session()?;

        unsafe {
            let connect = Owned(WinHttpConnect(session, host_w.as_ptr(), port, 0));
            if connect.0.is_null() {
                return Err(Error(format!("could not reach {host} (error {})", GetLastError())));
            }

            // Redirects are WinHTTP's to follow, and its default policy refuses https → http.
            let request = Owned(WinHttpOpenRequest(
                connect.0,
                verb.as_ptr(),
                path_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                if secure { WINHTTP_FLAG_SECURE } else { 0 },
            ));
            if request.0.is_null() {
                return Err(Error(format!("could not open the request (error {})", GetLastError())));
            }

            let headers = wide("Content-Type: application/x-www-form-urlencoded; charset=utf-8");
            let (header_ptr, header_len) = match body {
                Some(_) => (headers.as_ptr(), u32::MAX), // -1: NUL-terminated
                None => (std::ptr::null(), 0),
            };
            let bytes = body.unwrap_or("").as_bytes();
            let ok = WinHttpSendRequest(
                request.0,
                header_ptr,
                header_len,
                bytes.as_ptr().cast::<c_void>(),
                bytes.len() as u32,
                bytes.len() as u32,
                0,
            );
            if ok == 0 {
                return Err(Error(format!("could not send the request (error {})", GetLastError())));
            }
            if WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0 {
                return Err(Error(format!("no response from {host} (error {})", GetLastError())));
            }

            let status = number(&request, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0) as u16;
            Ok(Answer { request, _connect: connect, status })
        }
    }

    /// A numeric header of the answer, when it has one.
    fn number(request: &Owned, header: u32) -> Option<u32> {
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let ok = unsafe {
            WinHttpQueryHeaders(
                request.0,
                header | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                (&mut value as *mut u32).cast::<c_void>(),
                &mut size,
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(value)
    }

    /// Hand the body to `sink` a piece at a time.
    fn read(answer: &Answer, sink: &mut dyn FnMut(&[u8]) -> Result<(), Error>) -> Result<(), Error> {
        let request = answer.request.0;
        let mut buffer = vec![0u8; 64 << 10];
        unsafe {
            loop {
                let mut available: u32 = 0;
                if WinHttpQueryDataAvailable(request, &mut available) == 0 {
                    return Err(Error(format!("the response stopped early (error {})", GetLastError())));
                }
                if available == 0 {
                    return Ok(());
                }
                let want = available.min(buffer.len() as u32);
                let mut read: u32 = 0;
                if WinHttpReadData(request, buffer.as_mut_ptr().cast::<c_void>(), want, &mut read) == 0 {
                    return Err(Error(format!("could not read the response (error {})", GetLastError())));
                }
                if read == 0 {
                    return Ok(());
                }
                sink(&buffer[..read as usize])?;
            }
        }
    }

    pub fn send(url: &str, body: Option<&str>) -> Result<(u16, Vec<u8>), Error> {
        let (host, path) = split_url(url)?;
        let answer = open(&host, INTERNET_DEFAULT_HTTPS_PORT, &path, true, body)?;
        let mut raw: Vec<u8> = Vec::new();
        read(&answer, &mut |piece| {
            raw.extend_from_slice(piece);
            Ok(())
        })?;
        Ok((answer.status, raw))
    }

    pub fn download(
        url: &str,
        part: &Path,
        size: u64,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), Error> {
        // The tests' server is plain http on a port of its own; nothing else can reach this.
        let local = url.strip_prefix("http://").filter(|_| cfg!(test)).and_then(|rest| {
            let (address, path) = rest.split_once('/')?;
            let (host, port) = address.split_once(':')?;
            Some((host.to_string(), port.parse::<u16>().ok()?, format!("/{path}")))
        });
        let answer = match local {
            Some((host, port, path)) => open(&host, port, &path, false, None)?,
            None => {
                let (host, path) = split_url(url)?;
                open(&host, INTERNET_DEFAULT_HTTPS_PORT, &path, true, None)?
            }
        };
        if answer.status != 200 {
            return Err(Error(format!("{url}: the server answered {}", answer.status)));
        }
        let io = |e: std::io::Error| Error(format!("{}: {e}", part.display()));
        let mut file = std::fs::File::create(part).map_err(io)?;
        let mut done = 0u64;
        read(&answer, &mut |piece| {
            if cancel() {
                return Err(cancelled());
            }
            done += piece.len() as u64;
            if done > size {
                return Err(too_big(size));
            }
            file.write_all(piece).map_err(io)?;
            progress(done, size);
            Ok(())
        })?;
        // A server that hangs up early reads as a normal end to WinHTTP (curl calls it an error).
        if number(&answer.request, WINHTTP_QUERY_CONTENT_LENGTH).is_some_and(|length| done < u64::from(length)) {
            return Err(Error("the download stopped early".into()));
        }
        file.sync_all().map_err(io)
    }
}

// ── everywhere else: curl, so this is testable off Windows ─────────────────────────────────────

#[cfg(not(windows))]
mod curl_impl {
    use super::{cancelled, split_url, too_big, Error, AGENT};
    use std::io::Write;
    use std::path::Path;
    use std::process::{Command, Stdio};

    fn curl() -> Command {
        let mut command = Command::new("curl");
        command.arg("--silent").arg("--show-error").arg("--user-agent").arg(AGENT);
        command
    }

    fn missing(e: std::io::Error) -> Error {
        Error(format!("curl is needed for network access on this platform: {e}"))
    }

    /// curl writes the file; this watches it for progress, the size limit and cancel.
    pub fn download(
        url: &str,
        part: &Path,
        size: u64,
        progress: &mut dyn FnMut(u64, u64),
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), Error> {
        // Plain http is only the tests' server. A redirect is https or refused, tests included.
        let first = if cfg!(test) && url.starts_with("http://") { "=http" } else { "=https" };
        let mut child = curl()
            .args(["--fail", "--location", "--max-redirs", "10"])
            .args(["--proto", first, "--proto-redir", "=https"])
            // No --max-time: give up only when nothing has arrived for 30 s.
            .args(["--connect-timeout", "30", "--speed-limit", "1", "--speed-time", "30"])
            .arg("--output")
            .arg(part)
            .arg(url)
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(missing)?;
        let watched = loop {
            let ended = child.try_wait().map_err(|e| Error(e.to_string()));
            let done = std::fs::metadata(part).map_or(0, |m| m.len());
            if done > size {
                break Err(too_big(size));
            }
            if cancel() {
                break Err(cancelled());
            }
            progress(done, size);
            match ended {
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
                Ok(Some(status)) => break Ok(status),
                Err(e) => break Err(e),
            }
        };
        if watched.is_err() {
            let _ = child.kill();
        }
        let out = child.wait_with_output().map_err(|e| Error(e.to_string()))?;
        if !watched?.success() {
            return Err(Error(format!("download failed: {}", String::from_utf8_lossy(&out.stderr).trim())));
        }
        Ok(())
    }

    pub fn send(url: &str, body: Option<&str>) -> Result<(u16, Vec<u8>), Error> {
        // Same refusal as the Windows path: https or nothing, checked before curl is spawned.
        split_url(url)?;
        let mut command = curl();
        command
            .arg("--max-time")
            .arg("30")
            // The status code, on its own line, after the body: one call, both facts.
            .arg("--write-out")
            .arg("\n%{http_code}")
            .arg(url);
        if body.is_some() {
            command
                .arg("--header")
                .arg("Content-Type: application/x-www-form-urlencoded; charset=utf-8")
                .arg("--data-binary")
                .arg("@-");
        }
        let mut child =
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(missing)?;
        if let Some(text) = body {
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(text.as_bytes()).map_err(|e| Error(e.to_string()))?;
            }
        }
        let out = child.wait_with_output().map_err(|e| Error(e.to_string()))?;
        if !out.status.success() {
            return Err(Error(format!("curl failed: {}", String::from_utf8_lossy(&out.stderr).trim())));
        }
        let mut raw = out.stdout;
        let cut = raw.iter().rposition(|b| *b == b'\n').unwrap_or(raw.len());
        let status = String::from_utf8_lossy(&raw[cut..]).trim().parse::<u16>().unwrap_or(0);
        raw.truncate(cut);
        Ok((status, raw))
    }
}

#[cfg(test)]
mod tests {
    use super::{encode_form, fetch_to_file, get_to_file, percent_encode, split_url};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};

    /// A server for one request: `head`, then the pieces with a pause before each.
    fn serve(head: String, pieces: Vec<Vec<u8>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let Ok((mut socket, _)) = listener.accept() else { return };
            let _ = socket.read(&mut [0u8; 4096]);
            let _ = socket.write_all(head.as_bytes());
            for piece in pieces {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if socket.write_all(&piece).is_err() {
                    return;
                }
            }
        });
        url
    }

    fn ok(length: usize) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flint-http-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn get(url: &str, target: &Path, size: u64) -> Result<(), String> {
        fetch_to_file(url, target, size, &mut |_, _| {}, &|| false, &|_| Ok(())).map_err(|e| e.0)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_download_lands_under_its_name_and_replaces_what_was_there() {
        let dir = folder("good");
        let target = dir.join("model.bin");
        std::fs::write(&target, b"old").unwrap();
        // Left by a run that was killed.
        std::fs::write(dir.join("model.bin.part"), [9u8; 100]).unwrap();
        // Or a link planted under that name, which is removed and never written through.
        #[cfg(unix)]
        {
            std::fs::write(dir.join("victim"), b"mine").unwrap();
            std::fs::remove_file(dir.join("model.bin.part")).unwrap();
            std::os::unix::fs::symlink(dir.join("victim"), dir.join("model.bin.part")).unwrap();
        }
        let body: Vec<u8> = (0..=255).cycle().take(200_000).collect();
        let url = serve(ok(body.len()), body.chunks(50_000).map(<[u8]>::to_vec).collect());
        let mut seen = Vec::new();
        fetch_to_file(&url, &target, body.len() as u64, &mut |d, t| seen.push((d, t)), &|| false, &|part| {
            assert_eq!(std::fs::read(part).unwrap().len(), 200_000, "checked before it has its name");
            assert_eq!(std::fs::read(part.with_file_name("model.bin")).unwrap(), b"old");
            Ok(())
        })
        .unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), body);
        #[cfg(unix)]
        {
            assert_eq!(std::fs::read(dir.join("victim")).unwrap(), b"mine");
            std::fs::remove_file(dir.join("victim")).unwrap();
        }
        assert_eq!(names(&dir), ["model.bin"]);
        assert_eq!(seen.last(), Some(&(200_000, 200_000)));
        assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_download_leaves_nothing_and_keeps_the_old_file() {
        let dir = folder("bad");
        let target = dir.join("model.bin");
        std::fs::write(&target, b"old").unwrap();
        let untouched = |why: &str| {
            assert_eq!(names(&dir), ["model.bin"], "{why}");
            assert_eq!(std::fs::read(&target).unwrap(), b"old", "{why}");
        };
        // Too big, said up front and not.
        let big = vec![1u8; 5000];
        assert!(get(&serve(ok(big.len()), vec![big.clone()]), &target, 4999).unwrap_err().contains("larger"));
        untouched("too big");
        let unsaid = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_string();
        assert!(get(&serve(unsaid, vec![big.clone()]), &target, 100).unwrap_err().contains("larger"));
        untouched("too big, no length");
        // Cut short by the server.
        assert!(get(&serve(ok(10_000), vec![big.clone()]), &target, 10_000).is_err());
        untouched("cut short");
        // Not found is not a file.
        let gone = "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\n".to_string();
        assert!(get(&serve(gone, vec![b"nope".to_vec()]), &target, 4).is_err());
        untouched("404");
        // The caller's check (the SHA-256) refuses it.
        let url = serve(ok(5000), vec![big]);
        let refused = fetch_to_file(&url, &target, 5000, &mut |_, _| {}, &|| false, &|_| Err("wrong".into()));
        assert_eq!(refused.unwrap_err().0, "wrong");
        untouched("check");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cancel_half_way_stops_it_and_removes_the_part() {
        let dir = folder("cancel");
        let target = dir.join("model.bin");
        let url = serve(ok(40 * 100_000), vec![vec![0u8; 100_000]; 40]);
        let half = std::cell::Cell::new(false);
        let start = std::time::Instant::now();
        let done = fetch_to_file(
            &url,
            &target,
            40 * 100_000,
            &mut |done, total| half.set(done > 0 && done < total),
            &|| half.get(),
            &|_| Ok(()),
        );
        assert_eq!(done.unwrap_err().0, "Cancelled");
        assert!(start.elapsed().as_secs() < 3, "waited for the whole file");
        assert!(names(&dir).is_empty(), "{:?}", names(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_https_is_downloaded_and_no_redirect_to_http_is_followed() {
        let dir = folder("redirect");
        let target = dir.join("model.bin");
        let plain = serve(ok(4), vec![b"data".to_vec()]);
        let refused = get_to_file(&plain, &target, 4, &mut |_, _| {}, &|| false, &|_| Ok(()));
        assert!(refused.unwrap_err().0.contains("only https"));
        // Elsewhere the refusal is curl's; Windows' is WinHTTP's default, which an http server
        // cannot show: see `redirects_from_https_to_http_are_refused` below.
        #[cfg(not(windows))]
        {
            let to = serve(ok(4), vec![b"data".to_vec()]);
            let moved = format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n");
            assert!(get(&serve(moved, Vec::new()), &target, 4).is_err());
        }
        assert!(names(&dir).is_empty(), "{:?}", names(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 70 s of waiting, so by hand: `cargo test -p flint-core --lib http -- --ignored`.
    #[test]
    #[ignore]
    fn a_slow_download_goes_on_and_a_silent_one_is_given_up_after_30_s() {
        let dir = folder("stall");
        let target = dir.join("model.bin");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = socket.read(&mut [0u8; 4096]);
            let _ = socket.write_all(ok(1000).as_bytes());
            // 40 s of 100 bytes every 5 s, then nothing.
            for _ in 0..8 {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let _ = socket.write_all(&[0u8; 100]);
            }
            std::thread::sleep(std::time::Duration::from_secs(120));
        });
        let start = std::time::Instant::now();
        let mut last = 0;
        let done = fetch_to_file(&url, &target, 1000, &mut |d, _| last = d, &|| false, &|_| Ok(()));
        let seconds = start.elapsed().as_secs();
        assert!(done.is_err());
        assert!(last == 800 && (65..90).contains(&seconds), "{last} bytes, {seconds} s");
        assert!(names(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Needs the network, so by hand: `cargo test -p flint-core --lib http -- --ignored`.
    #[test]
    #[ignore]
    fn redirects_from_https_to_http_are_refused() {
        let dir = folder("https-redirect");
        let target = dir.join("page");
        let to = |url: &str| format!("https://httpbin.org/redirect-to?url={url}");
        get(&to("https%3A%2F%2Fexample.com%2F"), &target, 1 << 20).expect("https to https is followed");
        std::fs::remove_file(&target).unwrap();
        assert!(get(&to("http%3A%2F%2Fexample.com%2F"), &target, 1 << 20).is_err());
        assert!(names(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_value_survives_encoding() {
        // Every character Last.fm's own signature would break on: space, ampersand, the
        // non-ASCII a tag is full of, and the plus a naive encoder would turn into a space.
        assert_eq!(percent_encode("Sigur Rós"), "Sigur%20R%C3%B3s");
        assert_eq!(percent_encode("a&b=c"), "a%26b%3Dc");
        assert_eq!(percent_encode("1+1"), "1%2B1");
        assert_eq!(percent_encode("safe-_.~"), "safe-_.~");
    }

    #[test]
    fn fields_join_in_order() {
        let fields = vec![("method".into(), "track.love".into()), ("artist".into(), "A B".into())];
        assert_eq!(encode_form(&fields), "method=track.love&artist=A%20B");
    }

    /// Requests in a row go through the one session (audit E11). Needs the network, so it runs by
    /// hand: `cargo test -p flint-core --lib http -- --ignored`, on Windows for WinHTTP.
    #[test]
    #[ignore]
    fn requests_in_a_row_all_answer() {
        for _ in 0..3 {
            let r = super::get_form(crate::palette::SHARED_INDEX, &[]).unwrap();
            assert_eq!(r.status, 200);
        }
    }

    #[test]
    fn urls_split_into_host_and_path() {
        assert_eq!(
            split_url("https://ws.audioscrobbler.com/2.0/").unwrap(),
            ("ws.audioscrobbler.com".into(), "/2.0/".into())
        );
        assert_eq!(split_url("https://example.com").unwrap(), ("example.com".into(), "/".into()));
        assert!(split_url("http://example.com").is_err(), "plain http would put a session key in clear");
    }
}
