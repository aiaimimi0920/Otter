//! Strict HTTPS transport for `app_updater`: `rustls` + `webpki-roots`, allowlisted GitHub
//! release hosts, optional HTTP CONNECT / SOCKS5 proxy tunnel, and bounded/chunked body readers.
use crate::app_settings_document::{ProxyMode, ProxyProtocol, ProxySettings};
use rustls::{pki_types::ServerName, ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use url::Url;

const MAX_REDIRECTS: usize = 5;
const IO_TIMEOUT: Duration = Duration::from_secs(12);

pub fn is_allowed_release_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
        || raw.contains(['\\', '\n', '\t', '\r'])
    {
        return false;
    }
    match url.host_str() {
        Some("api.github.com") => raw == super::LATEST_API_URL,
        Some("github.com") => {
            raw.starts_with(&format!("{}/download/", super::RELEASES))
                && url.query().is_none()
                && url
                    .path()
                    .strip_prefix("/aiaimimi0920/Otter/releases/download/")
                    .and_then(|s| s.split_once('/'))
                    .is_some_and(|(tag, name)| {
                        super::parse_semver(tag).is_some()
                            && !name.is_empty()
                            && !name.contains(['/', '%'])
                    })
        }
        Some("objects.githubusercontent.com" | "release-assets.githubusercontent.com") => {
            url.path().starts_with("/github-production-release-asset/")
        }
        _ => false,
    }
}

fn allowed_hop(start: &str, current: &str) -> bool {
    is_allowed_release_url(current)
        && (start == current
            || (start != super::LATEST_API_URL
                && !current.starts_with("https://github.com/")
                && current != super::LATEST_API_URL))
}

// Resolve the Windows user's proxy for the origin, never passing signed asset queries to the child.
fn system_proxy(host: &str, alive: &AtomicBool) -> Result<ProxySettings, String> {
    const RESOLVE: &str = r#"
    $ErrorActionPreference='Stop'
    $url = [uri]$env:OTTER_ORIGIN
    $proxy = [Net.WebRequest]::GetSystemWebProxy().GetProxy($url)
    if ($proxy -and $proxy -ne $url) {
        if ($proxy.UserInfo) { throw 'proxy credentials not supported' }
        if ($proxy.AbsoluteUri.Length -gt 512) { throw 'proxy too long' }
        [Console]::Write($proxy.AbsoluteUri)
    }
    "#;
    let mut child = super::stage::powershell(RESOLVE)?
        .env("OTTER_ORIGIN", format!("https://{host}/"))
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|_| "Cannot start system proxy resolver")?;
    super::stage::wait_child(&mut child, alive, IO_TIMEOUT)?;
    let mut output = Vec::new();
    child
        .stdout
        .take()
        .ok_or("Missing proxy output")?
        .take(513)
        .read_to_end(&mut output)
        .map_err(|_| "Cannot resolve system proxy")?;
    if output.len() > 512 {
        return Err("Invalid system proxy".into());
    }
    let mut config = ProxySettings {
        mode: ProxyMode::Disabled,
        ..Default::default()
    };
    if !output.is_empty() {
        let error = "Invalid system proxy";
        let url =
            Url::parse(std::str::from_utf8(&output).map_err(|_| error)?).map_err(|_| error)?;
        if !url.username().is_empty()
            || url.password().is_some()
            || !matches!(url.path(), "" | "/")
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(error.into());
        }
        config.mode = ProxyMode::Custom;
        config.protocol = match url.scheme() {
            "http" => ProxyProtocol::Http,
            "https" => ProxyProtocol::Https,
            "socks5" => ProxyProtocol::Socks5,
            _ => return Err(error.into()),
        };
        config.address = format!(
            "{}:{}",
            url.host_str().ok_or(error)?,
            url.port_or_known_default().ok_or(error)?
        );
    }
    config.validate()?;
    Ok(config)
}

trait Tunnel: Read + Write {}
impl<T: Read + Write> Tunnel for T {}

fn tls_config() -> Result<Arc<ClientConfig>, String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    config_with_roots(roots)
}

fn config_with_roots(roots: RootCertStore) -> Result<Arc<ClientConfig>, String> {
    // The locked workspace enables only ring. Do not require a process-global provider.
    #[expect(
        deprecated,
        reason = "rustls 0.23.48 warns that the pinned ring backend lacks PQ support"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let cfg = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS init failed: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

// Split the existing connect budget across IPv4 and IPv6 answers.
fn dial_addresses(addrs: &[std::net::SocketAddr], alive: &AtomicBool) -> Result<TcpStream, String> {
    let start = std::time::Instant::now();
    for (i, addr) in addrs.iter().enumerate() {
        let remaining = IO_TIMEOUT.saturating_sub(start.elapsed());
        if !alive.load(Ordering::Acquire) || remaining.is_zero() {
            break;
        }
        let slice = remaining / (addrs.len() - i) as u32;
        if let Ok(stream) = TcpStream::connect_timeout(addr, slice) {
            return Ok(stream);
        }
    }
    Err("Connection failed or cancelled".into())
}

fn connect_tcp<'a>(
    host: &str,
    port: u16,
    proxy: &ProxySettings,
    alive: &'a AtomicBool,
    tls: &Arc<ClientConfig>,
) -> Result<Box<dyn Tunnel + 'a>, String> {
    let dial = |target: &str| -> Result<Cancellable<'a, TcpStream>, String> {
        let addrs: Vec<_> = target
            .to_socket_addrs()
            .map_err(|_| "DNS resolution failed")?
            .take(8)
            .collect();
        let s = dial_addresses(&addrs, alive)?;
        s.set_read_timeout(Some(IO_TIMEOUT))
            .and_then(|_| s.set_write_timeout(Some(IO_TIMEOUT)))
            .map_err(|_| "Cannot set transport timeout")?;
        // Both proxy negotiation and TLS handshakes can perform many socket operations
        // before the outer HTTP reader sees a single byte.
        Ok(Cancellable { inner: s, alive })
    };
    let resolved;
    let proxy = if proxy.mode == ProxyMode::System {
        resolved = system_proxy(host, alive)?;
        &resolved
    } else {
        proxy
    };
    if proxy.mode == ProxyMode::Disabled {
        return Ok(Box::new(dial(&format!("{host}:{port}"))?));
    }
    let socket = dial(&proxy.address)?;
    let mut stream: Box<dyn Tunnel + 'a> = if proxy.protocol == ProxyProtocol::Https {
        let (name, _) = proxy.address.rsplit_once(':').ok_or("Invalid proxy")?;
        let name = ServerName::try_from(name.trim_matches(['[', ']']).to_owned())
            .map_err(|_| "Invalid proxy host")?;
        let conn =
            ClientConnection::new(Arc::clone(tls), name).map_err(|_| "Proxy TLS init failed")?;
        Box::new(StreamOwned::new(conn, socket))
    } else {
        Box::new(socket)
    };
    match proxy.protocol {
        ProxyProtocol::Http | ProxyProtocol::Https => {
            let req = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n");
            stream
                .write_all(req.as_bytes())
                .map_err(|e| format!("Proxy CONNECT failed: {e}"))?;
            let head = read_http_head(&mut stream)?;
            let mut status = head
                .split("\r\n")
                .next()
                .unwrap_or_default()
                .split_ascii_whitespace();
            if !matches!(status.next(), Some("HTTP/1.1" | "HTTP/1.0"))
                || status.next() != Some("200")
            {
                return Err("Proxy CONNECT rejected".into());
            }
        }
        ProxyProtocol::Socks5 => {
            stream
                .write_all(&[0x05, 0x01, 0x00])
                .map_err(|e| format!("SOCKS5 greeting failed: {e}"))?;
            let mut reply = [0u8; 2];
            stream
                .read_exact(&mut reply)
                .map_err(|e| format!("SOCKS5 greeting read failed: {e}"))?;
            if reply != [0x05, 0x00] {
                return Err("SOCKS5 proxy rejected no-auth".into());
            }
            let hb = host.as_bytes();
            if hb.len() > 255 {
                return Err("Hostname too long".into());
            }
            let mut req = Vec::with_capacity(7 + hb.len());
            req.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, hb.len() as u8]);
            req.extend_from_slice(hb);
            req.extend_from_slice(&port.to_be_bytes());
            stream
                .write_all(&req)
                .map_err(|e| format!("SOCKS5 connect failed: {e}"))?;
            let mut hdr = [0u8; 4];
            stream
                .read_exact(&mut hdr)
                .map_err(|e| format!("SOCKS5 reply failed: {e}"))?;
            if hdr[..3] != [5, 0, 0] {
                return Err("SOCKS5 connect rejected".into());
            }
            let skip = match hdr[3] {
                0x01 => 6,
                0x04 => 18,
                0x03 => {
                    let mut len = [0u8; 1];
                    stream
                        .read_exact(&mut len)
                        .map_err(|e| format!("SOCKS5 addr read failed: {e}"))?;
                    if len[0] == 0 {
                        return Err("SOCKS5 empty address".into());
                    }
                    usize::from(len[0]) + 2
                }
                _ => return Err("SOCKS5 invalid address type".into()),
            };
            let mut sink = vec![0u8; skip];
            stream
                .read_exact(&mut sink)
                .map_err(|e| format!("SOCKS5 tail read failed: {e}"))?;
        }
    }
    if !alive.load(Ordering::Acquire) {
        return Err("Update cancelled".into());
    }
    Ok(stream)
}

fn read_http_head(reader: &mut impl Read) -> Result<String, String> {
    let mut buf = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    while buf.len() < 16 * 1024 {
        let n = reader
            .read(&mut byte)
            .map_err(|e| format!("Read header failed: {e}"))?;
        if n == 0 {
            break;
        }
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            return String::from_utf8(buf).map_err(|_| "Invalid HTTP header encoding".into());
        }
    }
    Err("Malformed or oversized HTTP header".into())
}

pub(super) fn https_get(
    start_url: &str,
    proxy: &ProxySettings,
    max_bytes: usize,
    api_json: bool,
    alive: &AtomicBool,
) -> Result<Vec<u8>, String> {
    proxy.validate()?;
    let cfg = tls_config()?;
    let mut current = start_url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        if !alive.load(Ordering::Acquire) || !allowed_hop(start_url, &current) {
            return Err("Blocked redirect outside GitHub release hosts".into());
        }
        let url = Url::parse(&current).map_err(|_| "Invalid release URL".to_owned())?;
        let host = url
            .host_str()
            .ok_or_else(|| "URL missing host".to_owned())?;
        let port = url.port_or_known_default().unwrap_or(443);
        let mut path = url.path().to_owned();
        if let Some(q) = url.query() {
            path.push('?');
            path.push_str(q);
        }
        let tcp = connect_tcp(host, port, proxy, alive, &cfg)?;
        let server = ServerName::try_from(host.to_owned())
            .map_err(|_| "Invalid TLS server name".to_owned())?;
        let conn = ClientConnection::new(Arc::clone(&cfg), server)
            .map_err(|e| format!("TLS handshake init failed: {e}"))?;
        let mut tls = StreamOwned::new(conn, tcp);
        let accept = if api_json {
            "application/vnd.github+json"
        } else {
            "application/octet-stream"
        };
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Otter/{}\r\nAccept: {accept}\r\nConnection: close\r\n\r\n",
            env!("CARGO_PKG_VERSION")
        );
        tls.write_all(req.as_bytes())
            .map_err(|e| format!("HTTPS request failed: {e}"))?;
        tls.flush()
            .map_err(|e| format!("HTTPS flush failed: {e}"))?;
        let mut tls = Cancellable { inner: tls, alive };
        let head = read_http_head(&mut tls)?;
        let mut lines = head.split("\r\n");
        let code: u16 = lines
            .next()
            .unwrap_or("")
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| "Invalid HTTP status line".to_owned())?;
        let (mut location, mut chunked, mut content_len) = (None, false, None::<usize>);
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let (key, val) = (k.trim(), v.trim());
                if key.eq_ignore_ascii_case("location") {
                    if location.replace(val.to_owned()).is_some() {
                        return Err("Ambiguous redirect".into());
                    }
                } else if key.eq_ignore_ascii_case("transfer-encoding") {
                    if chunked || !val.eq_ignore_ascii_case("chunked") {
                        return Err("Invalid transfer encoding".into());
                    }
                    chunked = true;
                } else if key.eq_ignore_ascii_case("content-length") {
                    if content_len.is_some() || !val.bytes().all(|b| b.is_ascii_digit()) {
                        return Err("Invalid Content-Length".into());
                    }
                    content_len = Some(val.parse().map_err(|_| "Invalid Content-Length")?);
                }
            }
        }
        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            let next = location.ok_or_else(|| "Redirect missing Location".to_owned())?;
            current = url
                .join(&next)
                .map_err(|_| "Invalid redirect URL".to_owned())?
                .to_string();
            continue;
        }
        if code != 200 {
            return Err(format!("HTTP {code}"));
        }
        return read_body(&mut tls, max_bytes, content_len, chunked);
    }
    Err("Too many redirects".into())
}

struct Cancellable<'a, T> {
    inner: T,
    alive: &'a AtomicBool,
}
impl<T> Cancellable<'_, T> {
    fn check(&self) -> std::io::Result<()> {
        if self.alive.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(std::io::Error::other("Update cancelled"))
        }
    }
}
impl<T: Read> Read for Cancellable<'_, T> {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.check()?;
        self.inner.read(bytes)
    }
}
impl<T: Write> Write for Cancellable<'_, T> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.check()?;
        self.inner.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.check()?;
        self.inner.flush()
    }
}

fn read_body(
    reader: &mut impl Read,
    max_bytes: usize,
    len: Option<usize>,
    chunked: bool,
) -> Result<Vec<u8>, String> {
    if let Some(len) = len {
        if len > max_bytes || chunked {
            return Err("Invalid response length".into());
        }
        let bytes = read_bounded(&mut reader.take(len as u64), len)?;
        if bytes.len() != len {
            return Err("Incomplete response".into());
        }
        Ok(bytes)
    } else if chunked {
        read_chunked(reader, max_bytes)
    } else {
        read_bounded(reader, max_bytes)
    }
}

fn read_bounded(reader: &mut impl Read, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                if out.len().saturating_add(n) > max_bytes {
                    return Err("Response exceeds size limit".into());
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(e) => return Err(format!("Read body failed: {e}")),
        }
    }
}

pub(super) fn read_chunked(reader: &mut impl Read, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let mut line = Vec::new();
        let mut b = [0u8; 1];
        while line.len() < 128 {
            let n = reader
                .read(&mut b)
                .map_err(|e| format!("Chunk header failed: {e}"))?;
            if n == 0 {
                return Err("Unexpected EOF in chunked stream".into());
            }
            line.push(b[0]);
            if line.ends_with(b"\r\n") {
                break;
            }
        }
        if !line.ends_with(b"\r\n") {
            return Err("Chunk header too long".into());
        }
        let s = std::str::from_utf8(&line)
            .map_err(|_| "Invalid chunk size".to_owned())?
            .trim();
        let hex = s.split(';').next().unwrap_or("");
        let len = usize::from_str_radix(hex, 16).map_err(|_| "Invalid chunk size".to_owned())?;
        if len == 0 {
            read_crlf(reader)?;
            return Ok(out);
        }
        if out.len().saturating_add(len) > max_bytes {
            return Err("Response exceeds size limit".into());
        }
        let start = out.len();
        out.resize(start + len, 0);
        reader
            .read_exact(&mut out[start..])
            .map_err(|e| format!("Chunk body failed: {e}"))?;
        read_crlf(reader)?;
    }
}

fn read_crlf(reader: &mut impl Read) -> Result<(), String> {
    let mut crlf = [0u8; 2];
    reader.read_exact(&mut crlf).map_err(|_| "Missing CRLF")?;
    if &crlf != b"\r\n" {
        return Err("Invalid chunk terminator".into());
    }
    Ok(())
}

#[cfg(test)]
#[path = "app_updater_proxy_tests.rs"]
mod proxy_tests;

#[cfg(test)]
#[path = "app_updater_http_tests.rs"]
mod tests;
