//! Tiny dependency-free HTTP/1.1 server: GET /search?q=...&limit=10&lang=fr|nl|de
//! Search responses carry the index lookup time in `X-Search-Micros` (and `Server-Timing`).
use crate::db::{Db, LANGS};
use crate::search::Searcher;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const PAGE: &str = include_str!("../assets/demo.html");

fn pct(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16) {
                Ok(v) => {
                    out.push(v);
                    i += 2;
                }
                Err(_) => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn handle(stream: TcpStream, db: &Db) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut rd = BufReader::new(stream.try_clone()?);
    let mut wr = stream;
    let mut searcher = Searcher::new(db);
    let (mut line, mut body, mut resp) = (String::new(), String::new(), Vec::new());
    loop {
        line.clear();
        if rd.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let mut parts = line.split_ascii_whitespace();
        let (method, target) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
        let mut close = false;
        let mut h = String::new();
        loop {
            h.clear();
            if rd.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
                break;
            }
            let l = h.to_ascii_lowercase();
            close |= l.starts_with("connection:") && l.contains("close");
        }
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        body.clear();
        let mut search_us: Option<f64> = None;
        let (status, ctype) = match (method.as_str(), path) {
            ("GET", "/search") => {
                let (mut q, mut limit, mut lang) = (String::new(), 10usize, None);
                for kv in query.split('&') {
                    let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                    match k {
                        "q" => q = pct(v),
                        "limit" => limit = v.parse().unwrap_or(10).min(100),
                        "lang" => lang = LANGS.iter().position(|l| *l == v),
                        _ => {}
                    }
                }
                let t = std::time::Instant::now();
                let hits = searcher.search(&q, limit, lang);
                search_us = Some(t.elapsed().as_secs_f64() * 1e6);
                searcher.to_json(&hits, &mut body);
                ("200 OK", "application/json")
            }
            ("GET", "/") => {
                body.push_str(PAGE);
                ("200 OK", "text/html; charset=utf-8")
            }
            ("GET", "/health") => {
                body.push_str("ok");
                ("200 OK", "text/plain")
            }
            _ => ("404 Not Found", "text/plain"),
        };
        resp.clear();
        write!(resp, "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\n", body.len())?;
        if let Some(us) = search_us {
            // time spent in the index alone, without HTTP parsing, JSON encoding or the network
            write!(
                resp,
                "X-Search-Micros: {us:.1}\r\nServer-Timing: search;dur={:.4}\r\nAccess-Control-Expose-Headers: X-Search-Micros, Server-Timing\r\n",
                us / 1000.0
            )?;
        }
        resp.extend_from_slice(b"\r\n");
        resp.extend_from_slice(body.as_bytes());
        wr.write_all(&resp)?;
        if close {
            return Ok(());
        }
    }
}

pub fn serve(db: Arc<Db>, addr: &str) -> std::io::Result<()> {
    let l = TcpListener::bind(addr)?;
    eprintln!("listening on http://{addr}");
    for s in l.incoming().flatten() {
        let db = db.clone();
        std::thread::spawn(move || {
            let _ = handle(s, &db);
        });
    }
    Ok(())
}
