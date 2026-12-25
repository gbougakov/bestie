//! Minimal streaming scanner for the BeSt XML dumps. Not a general XML parser: it relies on the
//! dumps having no CDATA, no comments inside records and no '>' inside attribute values.
use std::io::Read;

pub enum Event<'a> {
    /// (path below the record element with namespace prefixes stripped, raw escaped text)
    Leaf(&'a [u8], &'a [u8]),
    End,
}

fn local(name: &[u8]) -> &[u8] {
    match memchr::memchr(b':', name) {
        Some(i) => &name[i + 1..],
        None => name,
    }
}

pub fn scan<R: Read>(mut inp: R, rec: &[u8], mut cb: impl FnMut(Event)) {
    let mut buf: Vec<u8> = Vec::with_capacity(1 << 22);
    let mut chunk = vec![0u8; 1 << 20];
    let mut path: Vec<u8> = Vec::new();
    let (mut in_rec, mut pos, mut text_start, mut eof) = (false, 0usize, 0usize, false);
    loop {
        let lt = memchr::memchr(b'<', &buf[pos..]).map(|i| pos + i);
        let gt = lt.and_then(|lt| memchr::memchr(b'>', &buf[lt..]).map(|i| lt + i));
        let (lt, gt) = match (lt, gt) {
            (Some(a), Some(b)) => (a, b),
            _ => {
                if eof {
                    break;
                }
                buf.drain(..text_start);
                pos -= text_start;
                text_start = 0;
                let n = inp.read(&mut chunk).expect("read");
                if n == 0 {
                    eof = true;
                } else {
                    buf.extend_from_slice(&chunk[..n]);
                }
                continue;
            }
        };
        let tag = &buf[lt + 1..gt];
        match tag.first() {
            Some(b'?') | Some(b'!') | None => {}
            Some(b'/') => {
                if in_rec {
                    if path.is_empty() {
                        if local(&tag[1..]) == rec {
                            cb(Event::End);
                            in_rec = false;
                        }
                    } else {
                        let txt = &buf[text_start..lt];
                        if txt.iter().any(|b| !b.is_ascii_whitespace()) {
                            cb(Event::Leaf(&path, txt));
                        }
                        let cut = memchr::memrchr(b'/', &path).unwrap_or(0);
                        path.truncate(cut);
                    }
                }
            }
            Some(_) => {
                let selfclose = tag.last() == Some(&b'/');
                let nend = tag.iter().position(|b| b.is_ascii_whitespace() || *b == b'/').unwrap_or(tag.len());
                let name = local(&tag[..nend]);
                if !in_rec {
                    if name == rec && !selfclose {
                        in_rec = true;
                        path.clear();
                    }
                } else if !selfclose {
                    if !path.is_empty() {
                        path.push(b'/');
                    }
                    path.extend_from_slice(name);
                }
            }
        }
        pos = gt + 1;
        text_start = pos;
    }
}

pub fn unescape(s: &[u8]) -> String {
    let s = String::from_utf8_lossy(s);
    let s = s.trim();
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';') else { break };
        let ent = &rest[1..end];
        let rep = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match rep {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
