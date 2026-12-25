// Exploration tool: stream a BeSt XML file on stdin, emit one TSV row per record.
// usage: flatten <recordElement> <col,col,...>   (cols are paths below the record, '@attr' for record attributes)
// Repeated leaves are joined with '|'. Namespace prefixes are stripped.
use std::io::{self, BufWriter, Read, Write};

fn local(name: &[u8]) -> &[u8] {
    match name.iter().position(|&b| b == b':') {
        Some(i) => &name[i + 1..],
        None => name,
    }
}

fn unescape(s: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < s.len() {
        let b = s[i];
        if b == b'&' {
            if let Some(end) = s[i..].iter().position(|&c| c == b';') {
                let ent = &s[i + 1..i + end];
                let rep: Option<Vec<u8>> = match ent {
                    b"amp" => Some(b"&".to_vec()),
                    b"lt" => Some(b"<".to_vec()),
                    b"gt" => Some(b">".to_vec()),
                    b"quot" => Some(b"\"".to_vec()),
                    b"apos" => Some(b"'".to_vec()),
                    _ if ent.first() == Some(&b'#') => {
                        let n = if ent.get(1) == Some(&b'x') {
                            u32::from_str_radix(std::str::from_utf8(&ent[2..]).unwrap_or(""), 16).ok()
                        } else {
                            std::str::from_utf8(&ent[1..]).ok().and_then(|x| x.parse().ok())
                        };
                        n.and_then(char::from_u32).map(|c| c.to_string().into_bytes())
                    }
                    _ => None,
                };
                if let Some(r) = rep {
                    out.extend_from_slice(&r);
                    i += end + 1;
                    continue;
                }
            }
        }
        out.push(match b { b'\t' | b'\n' | b'\r' => b' ', b'|' => b'/', _ => b });
        i += 1;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rec = args[1].as_bytes().to_vec();
    let cols: Vec<Vec<u8>> = args[2].split(',').map(|s| s.as_bytes().to_vec()).collect();
    let mut vals: Vec<Vec<u8>> = vec![Vec::new(); cols.len()];
    let mut seen: Vec<bool> = vec![false; cols.len()];
    let mut unknown: std::collections::BTreeMap<Vec<u8>, u64> = Default::default();

    let stdin = io::stdin();
    let mut inp = stdin.lock();
    let mut out = BufWriter::with_capacity(1 << 20, io::stdout().lock());
    let mut buf: Vec<u8> = Vec::with_capacity(1 << 22);
    let mut chunk = vec![0u8; 1 << 20];
    let mut path: Vec<u8> = Vec::new(); // path below record
    let mut in_rec = false;
    let mut nrec: u64 = 0;
    let mut pos = 0usize;
    let mut text_start = 0usize;
    let mut eof = false;

    let mut put = |path: &[u8], v: &[u8], vals: &mut Vec<Vec<u8>>, seen: &mut Vec<bool>, unknown: &mut std::collections::BTreeMap<Vec<u8>, u64>| {
        if let Some(i) = cols.iter().position(|c| c == path) {
            if seen[i] { vals[i].push(b'|'); }
            seen[i] = true;
            unescape(v, &mut vals[i]);
        } else {
            *unknown.entry(path.to_vec()).or_default() += 1;
        }
    };

    loop {
        // find next '<'
        let lt = match buf[pos..].iter().position(|&b| b == b'<') { Some(i) => pos + i, None => usize::MAX };
        let gt = if lt != usize::MAX { buf[lt..].iter().position(|&b| b == b'>').map(|i| lt + i) } else { None };
        if lt == usize::MAX || gt.is_none() {
            if eof { break; }
            // compact & refill
            let keep_from = text_start.min(pos);
            buf.drain(..keep_from);
            pos -= keep_from; text_start -= keep_from;
            let n = inp.read(&mut chunk).unwrap();
            if n == 0 { eof = true; } else { buf.extend_from_slice(&chunk[..n]); }
            continue;
        }
        let gt = gt.unwrap();
        let tag = &buf[lt + 1..gt];
        if tag.first() == Some(&b'?') || tag.first() == Some(&b'!') {
        } else if tag.first() == Some(&b'/') {
            let name = local(&tag[1..]);
            if in_rec {
                if path.is_empty() && name == &rec[..] {
                    for (i, v) in vals.iter_mut().enumerate() {
                        if i > 0 { out.write_all(b"\t").unwrap(); }
                        out.write_all(v).unwrap();
                        v.clear();
                    }
                    out.write_all(b"\n").unwrap();
                    seen.iter_mut().for_each(|s| *s = false);
                    in_rec = false; nrec += 1;
                } else {
                    // leaf if text between text_start and lt directly followed open tag
                    let txt = buf[text_start..lt].to_vec();
                    if !txt.iter().all(|b| b.is_ascii_whitespace()) || false {
                        let p = path.clone();
                        put(&p, &txt, &mut vals, &mut seen, &mut unknown);
                    }
                    let cut = path.iter().rposition(|&b| b == b'/').unwrap_or(0);
                    path.truncate(cut);
                }
            }
        } else {
            let selfclose = tag.last() == Some(&b'/');
            let body = if selfclose { &tag[..tag.len() - 1] } else { tag };
            let nend = body.iter().position(|b| b.is_ascii_whitespace()).unwrap_or(body.len());
            let name = local(&body[..nend]).to_vec();
            if !in_rec {
                if name == rec {
                    in_rec = true; path.clear();
                    // attributes
                    let mut rest = &body[nend..];
                    while let Some(eq) = rest.iter().position(|&b| b == b'=') {
                        let an = rest[..eq].iter().filter(|b| !b.is_ascii_whitespace()).cloned().collect::<Vec<u8>>();
                        let q = rest[eq + 1];
                        let vend = rest[eq + 2..].iter().position(|&b| b == q).unwrap() + eq + 2;
                        let mut p = b"@".to_vec(); p.extend_from_slice(local(&an));
                        let v = rest[eq + 2..vend].to_vec();
                        put(&p, &v, &mut vals, &mut seen, &mut unknown);
                        rest = &rest[vend + 1..];
                    }
                }
            } else if !selfclose {
                if !path.is_empty() { path.push(b'/'); }
                path.extend_from_slice(&name);
            }
        }
        pos = gt + 1;
        text_start = pos;
    }
    out.flush().unwrap();
    eprintln!("{} records", nrec);
    for (k, v) in unknown { eprintln!("  unlisted path {} x{}", String::from_utf8_lossy(&k), v); }
}
