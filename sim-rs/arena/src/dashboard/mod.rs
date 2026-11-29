//! Loopback HTTP service for the local benchmark artifacts.
mod boards;
mod data;
mod fleet;
mod wire;
use pac_fleet::{boat::Config, process::Result};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
struct Dashboard {
    root: PathBuf,
    port: u16,
    snapshot: Mutex<Option<(Instant, Arc<Vec<u8>>)>>,
}
fn reply(
    stream: &mut TcpStream,
    status: &str,
    content: &str,
    body: &[u8],
    cache: &str,
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.0 {status}\r\nContent-Type: {content}\r\nContent-Length: {}\r\nCache-Control: {cache}\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}
fn error(
    stream: &mut TcpStream,
    code: u16,
    message: &str,
    explanation: &str,
) -> std::io::Result<()> {
    let body = format!(
        r#"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.01//EN"
        "http://www.w3.org/TR/html4/strict.dtd">
<html>
    <head>
        <meta http-equiv="Content-Type" content="text/html;charset=utf-8">
        <title>Error response</title>
    </head>
    <body>
        <h1>Error response</h1>
        <p>Error code: {code}</p>
        <p>Message: {message}.</p>
        <p>Error code explanation: {code} - {explanation}.</p>
    </body>
</html>
"#
    );
    write!(
        stream,
        "HTTP/1.0 {code} {message}\r\nConnection: close\r\nContent-Type: text/html;charset=utf-8\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body.as_bytes())
}
impl Dashboard {
    fn get(&self, mut stream: TcpStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut reader = BufReader::new(&stream);
        let bounded = |r: &mut BufReader<&TcpStream>| -> std::io::Result<Option<String>> {
            use std::io::Read;
            let mut s = String::new();
            let n = Read::take(r, 65537).read_line(&mut s)?;
            Ok((n > 0 && n <= 65536 && s.ends_with('\n')).then_some(s))
        };
        let Some(line) = bounded(&mut reader)? else {
            return Ok(());
        };
        let mut request = line.split_whitespace();
        let method = request.next();
        let path = request.next().unwrap_or("").split('?').next().unwrap_or("");
        let mut host = None;
        let mut ended = false;
        for _ in 0..100 {
            let Some(h) = bounded(&mut reader)? else {
                return Ok(());
            };
            if h.trim().is_empty() {
                ended = true;
                break;
            }
            if let Some((k, v)) = h.split_once(':') {
                if k.eq_ignore_ascii_case("host") && host.is_none() {
                    host = Some(v.trim().to_owned())
                }
            }
        }
        if !ended {
            return Ok(());
        }
        if method != Some("GET") {
            return reply(
                &mut stream,
                "501 Not Implemented",
                "text/plain",
                b"Unsupported method",
                "no-store",
            );
        }
        if ![
            format!("localhost:{}", self.port),
            format!("127.0.0.1:{}", self.port),
        ]
        .iter()
        .any(|h| Some(h) == host.as_ref())
        {
            return error(
                &mut stream,
                403,
                "Forbidden",
                "Request forbidden -- authorization will not help",
            );
        }
        let file = if matches!(path, "/" | "/benchmark") {
            Some((
                self.root.join("full-match/benchmark-dashboard.html"),
                "text/html; charset=utf-8",
                "no-store",
            ))
        } else {
            boards::art(&self.root, path).map(|p| (p, "image/png", "public, max-age=86400"))
        };
        if let Some((p, content, cache)) = file {
            if let Ok(b) = fs::read(p) {
                return reply(&mut stream, "200 OK", content, &b, cache);
            }
        }
        if path == "/api/fleet" {
            return match fleet::snapshot(&self.root) {
                Ok(v) => reply(&mut stream, "200 OK", "application/json", &wire::body(&v), "no-store"),
                Err(_) => reply(&mut stream, "503 Service Unavailable", "application/json", br#"{"error":"Fleet status unavailable"}"#, "no-store"),
            };
        }
        if path == "/api/benchmark" {
            let mut lock = self.snapshot.lock().unwrap_or_else(|p| p.into_inner());
            let now = Instant::now();
            if lock
                .as_ref()
                .is_none_or(|(t, _)| now.saturating_duration_since(*t) >= Duration::from_secs(3))
            {
                match data::snapshot(&self.root).map(|v| wire::body(&v)) {
                    Ok(b) => *lock = Some((now, Arc::new(b))),
                    Err(_) => {
                        return reply(
                            &mut stream,
                            "503 Service Unavailable",
                            "application/json",
                            br#"{"error":"Benchmark data is temporarily unavailable."}"#,
                            "no-store",
                        );
                    }
                }
            }
            let b = lock.as_ref().unwrap().1.clone();
            drop(lock);
            return reply(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                &b,
                "no-store",
            );
        }
        if let Some(s) = path
            .strip_prefix("/api/benchmark/boards/wave-")
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        {
            let result = s.parse::<u64>().map_or_else(
                |_| Ok(serde_json::json!({"replayed":false,"boards":[]})),
                |w| boards::training(&self.root, w),
            );
            return match result {
                Ok(v) => reply(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    &wire::body(&v),
                    "no-store",
                ),
                Err(_) => reply(
                    &mut stream,
                    "503 Service Unavailable",
                    "application/json",
                    br#"{"error":"Final boards are temporarily unavailable."}"#,
                    "no-store",
                ),
            };
        }
        error(
            &mut stream,
            404,
            "Not Found",
            "Nothing matches the given URI",
        )
    }
}
pub fn run(cfg: &Config, args: &[String]) -> Result<()> {
    let mut port = 47835;
    let mut open = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--open" => open = true,
            "--port" => {
                port = it
                    .next()
                    .ok_or("missing --port")?
                    .parse()
                    .map_err(|_| "invalid port")?
            }
            s if s.starts_with("--port=") => port = s[7..].parse().map_err(|_| "invalid port")?,
            "--help" | "-h" => {
                println!("benchmark-dashboard [--port PORT] [--open]");
                return Ok(());
            }
            _ => return Err(format!("unknown dashboard argument {arg}")),
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let url = format!("http://127.0.0.1:{port}/benchmark");
    println!("Engine benchmarks at {url}");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    if open {
        let _ = Command::new(if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        })
        .arg(&url)
        .spawn();
    }
    let server = Arc::new(Dashboard {
        root: cfg.root.clone(),
        port,
        snapshot: Mutex::new(None),
    });
    for conn in listener.incoming() {
        let s = server.clone();
        let stream = conn.map_err(|e| e.to_string())?;
        std::thread::spawn(move || {
            let _ = s.get(stream);
        });
    }
    Ok(())
}
