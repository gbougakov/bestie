//! Interactive terminal demo: type an address, see matches update on every keystroke.
use crate::db::Db;
use crate::search::{Level, Searcher};
use std::io::{Read, Write};
use std::process::Command;
use std::time::Instant;

fn stty(args: &[&str]) -> Option<String> {
    let out = Command::new("stty").args(args).stdin(std::process::Stdio::inherit()).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

pub fn run(db: &Db) -> std::io::Result<()> {
    let mut s = Searcher::new(db);
    s.search("warm up", 10, None);
    let saved = stty(&["-g"]).unwrap_or_default();
    stty(&["-icanon", "-echo", "-isig", "min", "1", "time", "0"]);
    let mut out = std::io::stdout();
    write!(out, "\x1b[?1049h")?;
    let mut query = String::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 256];
    loop {
        let (rows, cols) = stty(&["size"])
            .and_then(|v| {
                let mut it = v.split_whitespace().map(|x| x.parse::<usize>().unwrap_or(0));
                Some((it.next()?, it.next()?))
            })
            .filter(|&(r, c)| r > 0 && c > 0)
            .unwrap_or((24, 80));
        let limit = rows.saturating_sub(7).clamp(1, 12);
        let t = Instant::now();
        let hits = s.search(&query, limit, None);
        let us = t.elapsed().as_secs_f64() * 1e6;

        let mut f = String::from("\x1b[H\x1b[J");
        f.push_str(&format!("\x1b[1m Belgian address search\x1b[0m\x1b[2m   {} addresses · {:.0} MB index\x1b[0m\n\n", db.n_addrs, db.file_len() as f64 / 1e6));
        f.push_str(&format!(" \x1b[36m›\x1b[0m {}\x1b[s\n\n", clip(&query, cols.saturating_sub(4))));
        if query.trim().is_empty() {
            f.push_str("\x1b[2m   type a street, number, postal code or city — Esc to quit\x1b[0m\n");
        } else if hits.is_empty() {
            f.push_str("\x1b[2m   no match\x1b[0m\n");
        }
        for h in &hits {
            let label = s.label(h);
            let meta = match h.level {
                Level::Street => format!("street · {} addresses", db.doc(h.doc as usize).addr_count),
                _ => {
                    let id = if h.id != 0 { format!("id {}", h.id) } else { "building".to_string() };
                    let boxes = if h.n_boxes > 0 { format!(" · {} boxes", h.n_boxes) } else { String::new() };
                    format!("{id}{boxes}")
                }
            };
            let right = format!("{meta} · {}", s.source(h));
            let room = cols.saturating_sub(right.chars().count() + 6).max(10);
            let label = clip(&label, room);
            let pad = room - label.chars().count();
            f.push_str(&format!("   {label}{}  \x1b[2m{right}\x1b[0m\n", " ".repeat(pad)));
        }
        if !query.trim().is_empty() {
            f.push_str(&format!(
                "\n\x1b[2m   {} result{} in \x1b[0m\x1b[32m{:.0} µs\x1b[0m\x1b[2m ({:.3} ms)\x1b[0m\n",
                hits.len(),
                if hits.len() == 1 { "" } else { "s" },
                us,
                us / 1000.0
            ));
        }
        f.push_str("\x1b[u");
        out.write_all(f.as_bytes())?;
        out.flush()?;

        let n = std::io::stdin().read(&mut buf)?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        if chunk[0] == 27 {
            if n == 1 {
                break; // Esc
            }
            continue; // arrow keys and other escape sequences
        }
        let mut quit = false;
        for &b in chunk {
            match b {
                3 | 4 => quit = true, // Ctrl-C, Ctrl-D
                127 | 8 => {
                    query.pop();
                }
                21 => query.clear(), // Ctrl-U
                23 => {
                    // Ctrl-W: delete the last word
                    let t = query.trim_end().len();
                    query.truncate(query[..t].rfind(' ').map_or(0, |i| i + 1));
                }
                b'\r' | b'\n' | b'\t' => {}
                b if b < 32 => {}
                b => {
                    pending.push(b);
                    if let Ok(t) = std::str::from_utf8(&pending) {
                        query.push_str(t);
                        pending.clear();
                    } else if pending.len() > 4 {
                        pending.clear();
                    }
                }
            }
        }
        if quit {
            break;
        }
    }
    write!(out, "\x1b[?1049l")?;
    out.flush()?;
    if saved.trim().is_empty() {
        stty(&["sane"]);
    } else {
        stty(&[saved.trim()]);
    }
    Ok(())
}
