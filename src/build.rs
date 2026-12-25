//! Builds the index file straight from the BeSt full-download zip.
use crate::format::*;
use crate::text::tokens;
use crate::xml::{self, Event};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{self, Cursor, Read, Write};

type Names = [Option<String>; 3]; // fr, nl, de
const REGIONS: [&str; 3] = ["Brussels", "Flanders", "Wallonia"];

struct Addr {
    nis: u32,
    pom: u32,
    street: u32,
    id: u32,
    hnum: u32,
    x: i32,
    y: i32,
    postal: u16,
    region: u8,
    pos_ok: bool,
    hsuf: Box<str>,
    boxn: Box<str>,
}

fn other<E: std::fmt::Display>(e: E) -> io::Error {
    io::Error::other(e.to_string())
}

fn open_inner(zip_path: &str, prefix: &str) -> io::Result<Option<zip::ZipArchive<Cursor<Vec<u8>>>>> {
    let mut outer = zip::ZipArchive::new(File::open(zip_path)?).map_err(other)?;
    let name = outer.file_names().find(|n| n.starts_with(prefix) && n[prefix.len()..].starts_with(|c: char| c.is_ascii_digit())).map(String::from);
    let Some(name) = name else { return Ok(None) };
    let mut data = Vec::new();
    outer.by_name(&name).map_err(other)?.read_to_end(&mut data)?;
    Ok(Some(zip::ZipArchive::new(Cursor::new(data)).map_err(other)?))
}

fn num(b: &[u8]) -> u32 {
    let mut v = 0u32;
    for &c in b {
        if c.is_ascii_digit() {
            v = v.wrapping_mul(10).wrapping_add((c - b'0') as u32);
        }
    }
    v
}

fn parse_named(zip_path: &str, prefix: &str, rec: &str) -> io::Result<Vec<(u32, Names)>> {
    let mut out = Vec::new();
    let Some(mut inner) = open_inner(zip_path, prefix)? else { return Ok(out) };
    let f = inner.by_index(0).map_err(other)?;
    let (mut id, mut names, mut lang) = (0u32, Names::default(), 3usize);
    xml::scan(f, rec.as_bytes(), |ev| match ev {
        Event::Leaf(b"code/objectIdentifier", t) => id = num(t),
        Event::Leaf(b"name/language", t) => {
            lang = match t {
                b"fr" => 0,
                b"nl" => 1,
                b"de" => 2,
                _ => 3,
            }
        }
        Event::Leaf(b"name/spelling", t) => {
            if lang < 3 && names[lang].is_none() {
                names[lang] = Some(xml::unescape(t).trim_end_matches('_').trim().to_string());
            }
        }
        Event::Leaf(..) => {}
        Event::End => {
            out.push((id, std::mem::take(&mut names)));
            lang = 3;
        }
    });
    Ok(out)
}

fn parse_house(s: &str) -> (u32, Box<str>) {
    let d = s.bytes().take_while(u8::is_ascii_digit).count();
    if d == 0 || d > 7 || (d > 1 && s.starts_with('0')) || (d < s.len() && &s[..d] == "0") {
        return (0, if s == "0" { "".into() } else { trunc(s) });
    }
    (s[..d].parse().unwrap(), trunc(&s[d..]))
}

fn trunc(s: &str) -> Box<str> {
    let mut e = s.len().min(255);
    while !s.is_char_boundary(e) {
        e -= 1;
    }
    s[..e].into()
}

fn parse_addresses(zip_path: &str, region: u8, proposed: bool) -> io::Result<Vec<Addr>> {
    let mut out = Vec::new();
    let prefix = format!("{}Address", REGIONS[region as usize]);
    let Some(mut inner) = open_inner(zip_path, &prefix)? else { return Ok(out) };
    let f = inner.by_index(0).map_err(other)?;
    let blank = || Addr { nis: 0, pom: 0, street: 0, id: 0, hnum: 0, x: 0, y: 0, postal: 0, region, pos_ok: false, hsuf: "".into(), boxn: "".into() };
    let (mut a, mut keep) = (blank(), false);
    xml::scan(f, b"address", |ev| match ev {
        Event::Leaf(p, t) => match p {
            b"code/objectIdentifier" => a.id = num(t),
            b"position/pointGeometry/point/pos" => {
                let s = std::str::from_utf8(t).unwrap_or("");
                let mut it = s.split_ascii_whitespace().map(|v| v.parse::<f64>().unwrap_or(0.0));
                let (x, y) = (it.next().unwrap_or(0.0), it.next().unwrap_or(0.0));
                a.pos_ok = x > 450_000.0 && x < 850_000.0 && y > 480_000.0 && y < 800_000.0;
                a.x = (x * 100.0).round() as i32;
                a.y = (y * 100.0).round() as i32;
            }
            b"addressStatus/status" => keep = t == b"current" || (proposed && t == b"proposed"),
            b"boxNumber" => a.boxn = trunc(&xml::unescape(t)),
            b"houseNumber" => (a.hnum, a.hsuf) = parse_house(&xml::unescape(t)),
            b"hasStreetName/objectIdentifier" => a.street = num(t),
            b"hasMunicipality/objectIdentifier" => a.nis = num(t),
            b"hasPostalInfo/objectIdentifier" => a.postal = num(t) as u16,
            b"hasPartOfMunicipality/objectIdentifier" => a.pom = num(t),
            _ => {}
        },
        Event::End => {
            let done = std::mem::replace(&mut a, blank());
            if keep {
                out.push(done);
            }
            keep = false;
        }
    });
    Ok(out)
}

fn numeric_box(b: &str) -> Option<u32> {
    if b.is_empty() || b.len() > 9 || !b.bytes().all(|c| c.is_ascii_digit()) || (b.len() > 1 && b.starts_with('0')) {
        return None;
    }
    b.parse().ok()
}

/// Block layout, addresses sorted by (house number, suffix, box):
///   house: varint(dnum<<2 | has_suffix<<1 | multi) [u8 len, suffix] [varint n_addr-2 if multi]
///   addr:  varint(zigzag(id delta)<<4 | pos_kind<<2 | box_kind) [box] [varint zz(dx), varint zz(dy)]
///   pos_kind: 0 new position (cm deltas follow), 1 same as previous address, 2 unknown
///   box_kind: 0 none, 1 previous numeric box + 1, 2 literal (u8 len, bytes), 3 numeric (varint)
fn encode_block(addrs: &[Addr], out: &mut Vec<u8>) {
    let (mut ph, mut pid, mut px, mut py) = (0u32, 0i64, 0i32, 0i32);
    let mut i = 0;
    while i < addrs.len() {
        let a = &addrs[i];
        let mut j = i + 1;
        while j < addrs.len() && addrs[j].hnum == a.hnum && addrs[j].hsuf == a.hsuf {
            j += 1;
        }
        let n = j - i;
        let has_suf = !a.hsuf.is_empty();
        put_varint(out, ((a.hnum - ph) as u64) << 2 | (has_suf as u64) << 1 | (n > 1) as u64);
        if has_suf {
            out.push(a.hsuf.len() as u8);
            out.extend_from_slice(a.hsuf.as_bytes());
        }
        if n > 1 {
            put_varint(out, (n - 2) as u64);
        }
        ph = a.hnum;
        let mut pbox: Option<u32> = None;
        for a in &addrs[i..j] {
            let nb = numeric_box(&a.boxn);
            let bk: u64 = match (nb, pbox) {
                _ if a.boxn.is_empty() => 0,
                (Some(v), Some(p)) if v == p + 1 => 1,
                (Some(_), _) => 3,
                _ => 2,
            };
            let pk: u64 = if !a.pos_ok {
                2
            } else if a.x == px && a.y == py {
                1
            } else {
                0
            };
            put_varint(out, zz(a.id as i64 - pid) << 4 | pk << 2 | bk);
            pid = a.id as i64;
            match bk {
                2 => {
                    out.push(a.boxn.len() as u8);
                    out.extend_from_slice(a.boxn.as_bytes());
                }
                3 => put_varint(out, nb.unwrap() as u64),
                _ => {}
            }
            if pk == 0 {
                put_varint(out, zz((a.x - px) as i64));
                put_varint(out, zz((a.y - py) as i64));
                px = a.x;
                py = a.y;
            }
            pbox = nb;
        }
        i = j;
    }
}

struct DocB {
    street_id: u32,
    block_off: u32,
    addr_count: u32,
    max_hnum: u32,
    names: [u32; 3],
    muni: u16,
    postal: u16,
    pom: u16,
    region: u8,
    ntok: u8,
}

#[derive(Default)]
struct Strings {
    bytes: Vec<u8>,
    map: HashMap<String, u32>,
}
impl Strings {
    fn add(&mut self, s: &Option<String>) -> u32 {
        let Some(s) = s else { return 0 };
        if let Some(&o) = self.map.get(s) {
            return o;
        }
        let t = trunc(s);
        let o = self.bytes.len() as u32 + 1;
        self.bytes.push(t.len() as u8);
        self.bytes.extend_from_slice(t.as_bytes());
        self.map.insert(s.clone(), o);
        o
    }
    fn names(&mut self, n: &Names) -> [u32; 3] {
        [self.add(&n[0]), self.add(&n[1]), self.add(&n[2])]
    }
}

pub fn build(zip_path: &str, out_path: &str, proposed: bool) -> io::Result<()> {
    let t0 = std::time::Instant::now();
    // 1. parse everything; the three address files in parallel
    let (addr_sets, small) = std::thread::scope(|s| {
        let hs: Vec<_> = (0..3u8).map(|r| s.spawn(move || parse_addresses(zip_path, r, proposed))).collect();
        let small = s.spawn(move || -> io::Result<_> {
            let mut streets: HashMap<(u8, u32), Names> = HashMap::new();
            let mut munis: BTreeMap<u32, Names> = BTreeMap::new();
            for (r, name) in REGIONS.iter().enumerate() {
                for (id, n) in parse_named(zip_path, &format!("{name}StreetName"), "streetName")? {
                    streets.insert((r as u8, id), n);
                }
                for (id, n) in parse_named(zip_path, &format!("{name}Municipality"), "municipality")? {
                    munis.insert(id, n);
                }
            }
            let poms = parse_named(zip_path, "WalloniaPartOfMunicipality", "partOfMunicipality")?;
            let postal_names: HashMap<u32, Names> = parse_named(zip_path, "FlandersPostalInfo", "postalInfo")?.into_iter().collect();
            Ok((streets, munis, poms, postal_names))
        });
        (hs.into_iter().map(|h| h.join().unwrap()).collect::<Vec<_>>(), small.join().unwrap())
    });
    let (streets, mut munis, poms, postal_names) = small?;
    let mut addrs: Vec<Addr> = Vec::new();
    for set in addr_sets {
        addrs.append(&mut set?);
    }
    eprintln!("parsed {} addresses, {} streets in {:.1}s", addrs.len(), streets.len(), t0.elapsed().as_secs_f64());

    // 2. sort into (municipality, postal, part-of-municipality, street) units, then by house and box
    let box_key = |b: &str| -> (u8, u32) {
        match numeric_box(b) {
            _ if b.is_empty() => (0, 0),
            Some(v) => (1, v),
            None => (2, 0),
        }
    };
    addrs.sort_unstable_by(|a, b| {
        (a.nis, a.postal, a.pom, a.region, a.street, a.hnum, &a.hsuf, box_key(&a.boxn), &a.boxn, a.id).cmp(&(
            b.nis,
            b.postal,
            b.pom,
            b.region,
            b.street,
            b.hnum,
            &b.hsuf,
            box_key(&b.boxn),
            &b.boxn,
            b.id,
        ))
    });
    for a in &addrs {
        munis.entry(a.nis).or_default();
    }
    let muni_idx: HashMap<u32, u16> = munis.keys().enumerate().map(|(i, &k)| (k, i as u16)).collect();
    let pom_idx: HashMap<u32, u16> = poms.iter().enumerate().map(|(i, (id, _))| (*id, i as u16 + 1)).collect();

    let mut strings = Strings::default();
    let mut blocks: Vec<u8> = Vec::new();
    let mut docs: Vec<DocB> = Vec::new();
    let mut doc_tokens: Vec<Vec<String>> = Vec::new();
    let (mut i, mut skipped, mut n_addrs) = (0usize, 0usize, 0u64);
    while i < addrs.len() {
        let a = &addrs[i];
        let key = (a.nis, a.postal, a.pom, a.region, a.street);
        let mut j = i + 1;
        while j < addrs.len() && (addrs[j].nis, addrs[j].postal, addrs[j].pom, addrs[j].region, addrs[j].street) == key {
            j += 1;
        }
        let Some(names) = streets.get(&(a.region, a.street)).filter(|n| n.iter().any(Option::is_some)) else {
            skipped += j - i;
            i = j;
            continue;
        };
        let block_off = blocks.len() as u32;
        encode_block(&addrs[i..j], &mut blocks);
        let mut toks = BTreeSet::new();
        let (mut ntok, mut ntok_max) = (127usize, 0usize);
        for n in names.iter().flatten() {
            let t = tokens(n);
            ntok = ntok.min(t.len());
            ntok_max = ntok_max.max(t.len());
            toks.extend(t);
        }
        let ntok = ntok | if ntok_max > ntok { 0x80 } else { 0 }; // high bit: token count differs per language
        doc_tokens.push(toks.into_iter().collect());
        docs.push(DocB {
            street_id: a.street,
            block_off,
            addr_count: (j - i) as u32,
            max_hnum: addrs[j - 1].hnum,
            names: strings.names(names),
            muni: muni_idx[&a.nis],
            postal: a.postal,
            pom: *pom_idx.get(&a.pom).unwrap_or(&0),
            region: a.region,
            ntok: ntok.min(255) as u8,
        });
        n_addrs += (j - i) as u64;
        i = j;
    }
    assert!(blocks.len() < u32::MAX as usize);
    drop(addrs);

    // 3. vocabulary: street-name tokens -> doc postings, area-name tokens -> doc ranges
    #[derive(Default)]
    struct Tok {
        post: Vec<u32>,
        ranges: Vec<(u32, u32)>,
    }
    let mut vocab: BTreeMap<String, Tok> = BTreeMap::new();
    for (d, toks) in doc_tokens.iter().enumerate() {
        for t in toks {
            vocab.entry(t.clone()).or_default().post.push(d as u32);
        }
    }
    let muni_names: Vec<&Names> = munis.values().collect();
    let mut add_runs = |key: &dyn Fn(&DocB) -> (u16, u16, u16), toks_of: &dyn Fn(&DocB) -> BTreeSet<String>| {
        let mut s = 0;
        while s < docs.len() {
            let mut e = s + 1;
            while e < docs.len() && key(&docs[e]) == key(&docs[s]) {
                e += 1;
            }
            for t in toks_of(&docs[s]) {
                let r = &mut vocab.entry(t).or_default().ranges;
                match r.last_mut() {
                    Some(l) if l.1 == s as u32 => l.1 = e as u32,
                    _ => r.push((s as u32, e as u32)),
                }
            }
            s = e;
        }
    };
    let name_toks = |n: &Names| -> BTreeSet<String> { n.iter().flatten().flat_map(|s| tokens(s)).collect() };
    add_runs(&|d| (d.muni, 0, 0), &|d| name_toks(muni_names[d.muni as usize]));
    add_runs(&|d| (d.muni, d.postal, 0), &|d| {
        let mut t = BTreeSet::from([format!("{:04}", d.postal)]);
        if d.region == 1 {
            if let Some(n) = postal_names.get(&(d.postal as u32)) {
                t.extend(name_toks(n));
            }
        }
        t
    });
    add_runs(&|d| (d.muni, d.postal, d.pom), &|d| if d.pom == 0 { BTreeSet::new() } else { name_toks(&poms[d.pom as usize - 1].1) });

    // 4. serialise
    let mut sec: Vec<Vec<u8>> = vec![Vec::new(); NSEC];
    let w32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    let w16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    for (nis, n) in &munis {
        w32(&mut sec[S_MUNIS], *nis);
        for o in strings.names(n) {
            w32(&mut sec[S_MUNIS], o);
        }
    }
    for n in std::iter::once(&Names::default()).chain(poms.iter().map(|p| &p.1)) {
        for o in strings.names(n) {
            w32(&mut sec[S_POMS], o);
        }
    }
    for d in &docs {
        let v = &mut sec[S_DOCS];
        for x in [d.street_id, d.block_off, d.addr_count, d.max_hnum, d.names[0], d.names[1], d.names[2]] {
            w32(v, x);
        }
        for x in [d.muni, d.postal, d.pom] {
            w16(v, x);
        }
        v.push(d.region);
        v.push(d.ntok);
    }
    let words = docs.len().div_ceil(64);
    let mut pfx1 = vec![0u64; 36 * words];
    let mut n_bitmaps = 0;
    for (t, tok) in &vocab {
        let (vo, po, ao) = (sec[S_VOC_BYTES].len() as u32, sec[S_POST_BYTES].len() as u32, (sec[S_AREA_RANGES].len() / 8) as u32);
        w32(&mut sec[S_VOC_OFF], vo);
        w32(&mut sec[S_POST_OFF], po);
        w32(&mut sec[S_AREA_OFF], ao);
        sec[S_VOC_BYTES].extend_from_slice(t.as_bytes());
        let mut list = Vec::new();
        let mut prev = 0;
        for &d in &tok.post {
            put_varint(&mut list, (d - prev) as u64);
            prev = d;
        }
        let c = match t.as_bytes()[0] {
            c @ b'0'..=b'9' => (c - b'0') as usize,
            c => (c - b'a') as usize + 10,
        };
        for &d in &tok.post {
            pfx1[c * words + (d as usize >> 6)] |= 1 << (d & 63);
        }
        if list.len() > words * 8 {
            // very common word: a bitmap is both smaller and much faster to merge
            let mut bm = vec![0u64; words];
            for &d in &tok.post {
                bm[d as usize >> 6] |= 1 << (d & 63);
            }
            let at = sec[S_POST_OFF].len() - 4;
            sec[S_POST_OFF][at..].copy_from_slice(&(po | POST_BITMAP).to_le_bytes());
            list = bm.iter().flat_map(|w| w.to_le_bytes()).collect();
            n_bitmaps += 1;
        }
        sec[S_POST_BYTES].extend_from_slice(&list);
        for &(a, b) in &tok.ranges {
            w32(&mut sec[S_AREA_RANGES], a);
            w32(&mut sec[S_AREA_RANGES], b);
        }
    }
    let (vo, po, ao) = (sec[S_VOC_BYTES].len() as u32, sec[S_POST_BYTES].len() as u32, (sec[S_AREA_RANGES].len() / 8) as u32);
    w32(&mut sec[S_VOC_OFF], vo);
    w32(&mut sec[S_POST_OFF], po);
    w32(&mut sec[S_AREA_OFF], ao);
    sec[S_PFX1] = pfx1.iter().flat_map(|w| w.to_le_bytes()).collect();
    eprintln!("{n_bitmaps} posting lists stored as bitmaps");
    sec[S_STRINGS] = strings.bytes;
    sec[S_BLOCKS] = blocks;

    let mut head = Vec::with_capacity(HEADER_LEN);
    head.extend_from_slice(&MAGIC);
    for x in [docs.len() as u32, vocab.len() as u32, munis.len() as u32, poms.len() as u32 + 1] {
        w32(&mut head, x);
    }
    head.extend_from_slice(&n_addrs.to_le_bytes());
    let mut off = (HEADER_LEN + 7) & !7;
    let mut offs = Vec::new();
    for s in &sec {
        offs.push(off);
        head.extend_from_slice(&(off as u64).to_le_bytes());
        head.extend_from_slice(&(s.len() as u64).to_le_bytes());
        off = (off + s.len() + 7) & !7;
    }
    let mut f = io::BufWriter::new(File::create(out_path)?);
    f.write_all(&head)?;
    let mut at = head.len();
    for (s, &o) in sec.iter().zip(&offs) {
        f.write_all(&vec![0u8; o - at])?;
        f.write_all(s)?;
        at = o + s.len();
    }
    f.flush()?;

    let names = [
        "municipalities",
        "parts of municipalities",
        "docs",
        "strings",
        "vocab offsets",
        "vocab",
        "posting offsets",
        "postings",
        "area offsets",
        "area ranges",
        "address blocks",
        "1-char prefix bitmaps",
    ];
    eprintln!("{} addresses in {} street units, {} tokens; {} addresses skipped (unknown street)", n_addrs, docs.len(), vocab.len(), skipped);
    for (n, s) in names.iter().zip(&sec) {
        eprintln!("  {:24} {:>12} bytes", n, s.len());
    }
    eprintln!("  {:24} {:>12} bytes  ({:.2} bytes/address)  built in {:.1}s", "TOTAL", at, at as f64 / n_addrs as f64, t0.elapsed().as_secs_f64());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Block, BoxV};

    fn addr(id: u32, house: &str, boxn: &str, x: i32, y: i32, pos_ok: bool) -> Addr {
        let (hnum, hsuf) = parse_house(house);
        Addr { nis: 0, pom: 0, street: 0, id, hnum, x, y, postal: 0, region: 0, pos_ok, hsuf, boxn: boxn.into() }
    }

    #[test]
    fn house_numbers() {
        assert_eq!(parse_house("16"), (16, "".into()));
        assert_eq!(parse_house("12B"), (12, "B".into()));
        assert_eq!(parse_house("0"), (0, "".into()));
        assert_eq!(parse_house("ZN"), (0, "ZN".into()));
        assert_eq!(parse_house("007"), (0, "007".into())); // keeps leading zeros verbatim
    }

    #[test]
    fn block_roundtrip() {
        // already in block order: house number, suffix, box
        let addrs = vec![
            addr(900, "2", "", 64_000_000, 67_000_000, true),
            addr(17, "12", "", 64_000_150, 67_000_020, true),
            addr(18, "12B", "", 64_000_300, 67_000_040, true),
            addr(5, "12B", "1", 64_000_300, 67_000_040, true),
            addr(6, "12B", "2", 64_000_300, 67_000_040, true),
            addr(7, "12B", "0007", 64_000_310, 67_000_040, true),
            addr(8, "12B", "b  1", 0, 0, false),
            addr(1_000_000, "120", "7", 64_002_000, 66_999_000, true),
        ];
        let mut bytes = Vec::new();
        encode_block(&addrs, &mut bytes);
        let mut blk = Block::new(&bytes, addrs.len() as u32);
        let mut got = Vec::new();
        while let Some(h) = blk.next_house() {
            for _ in 0..h.n {
                let a = blk.next_addr();
                let boxn = match a.boxv {
                    BoxV::None => String::new(),
                    BoxV::Num(v) => v.to_string(),
                    BoxV::Lit(s) => s.to_string(),
                };
                got.push((a.id, h.num, h.suf.to_string(), boxn, a.pos_ok, a.x, a.y));
            }
        }
        assert_eq!(got.len(), addrs.len());
        let (mut x, mut y) = (0, 0);
        for (g, a) in got.iter().zip(&addrs) {
            if a.pos_ok {
                (x, y) = (a.x, a.y);
            }
            // an address without coordinates reports the previous position, flagged as unknown
            assert_eq!(*g, (a.id, a.hnum, a.hsuf.to_string(), a.boxn.to_string(), a.pos_ok, x, y));
        }
    }
}
