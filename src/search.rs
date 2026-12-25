//! The autocomplete query engine.
//!
//! A query is split into tokens. Text tokens are prefix-matched against street-name words (posting
//! lists) and area names (doc ranges); tokens starting with a digit can be a postal code, a street
//! word ("Rue du 8 Mai"), a house number or a box. Every plausible reading is tried, cheapest first.
use crate::db::{or_bytes, rd32, AddrRec, BoxV, Db, Doc, House, LANG_ORDER};
use crate::format::*;
use crate::text::{norm_box, prefix_dist, tokens};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Street,
    House,
    Address,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub doc: u32,
    pub level: Level,
    pub hnum: u32,
    pub hsuf: String,
    pub boxn: String,
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub pos_ok: bool,
    pub n_boxes: u32,
    pub lang: u8,
}

/// Per-token doc sets: `m` = every doc the token can match, `s` street-name prefix,
/// `sx` street-name exact, `ax` area-name exact.
struct Tm {
    m: Vec<u64>,
    s: Vec<u64>,
    sx: Vec<u64>,
    ax: Vec<u64>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Role {
    Text,
    Skip,
    Postal,
    Word,
    House,
    /// House number and box typed as one word: "12b3".
    HouseBox,
    Suffix,
    Box,
}

struct Qt {
    s: String,
    numeric: bool,
    tm: Option<Tm>,
    pmask: Option<Vec<u64>>,
    wmask: Option<Vec<u64>>,
    house: Option<(u32, String)>,
    glued: Option<(u32, String, String)>,
}

const BOX_WORDS: [&str; 8] = ["bus", "bte", "boite", "box", "bt", "bfk", "b", "boîte"];

fn any(m: &[u64]) -> bool {
    m.iter().any(|&w| w != 0)
}

pub struct Searcher<'a> {
    pub db: &'a Db,
    words: usize,
    cands: Vec<u64>,
}

impl<'a> Searcher<'a> {
    pub fn new(db: &'a Db) -> Self {
        Searcher { db, words: db.n_docs.div_ceil(64), cands: Vec::new() }
    }

    fn text_mask(&self, tok: &str, prefix: bool, fuzzy: bool) -> Tm {
        let db = self.db;
        let z = || vec![0u64; self.words];
        let mut tm = Tm { m: z(), s: z(), sx: z(), ax: z() };
        let key = tok.as_bytes();
        let (lo, hi) = db.prefix_range(key);
        if lo < db.n_tokens && db.token(lo) == key {
            db.or_postings(lo, &mut tm.sx);
            db.or_areas(lo, &mut tm.ax);
        }
        if prefix && key.len() == 1 && key[0].is_ascii_alphanumeric() {
            let c = if key[0].is_ascii_digit() { key[0] - b'0' } else { key[0] - b'a' + 10 } as usize;
            or_bytes(&db.sec(S_PFX1)[c * self.words * 8..(c + 1) * self.words * 8], &mut tm.s);
            for t in lo..hi {
                db.or_areas(t, &mut tm.m);
            }
        } else if prefix {
            for t in lo..hi {
                db.or_postings(t, &mut tm.s);
                db.or_areas(t, &mut tm.m);
            }
        } else {
            tm.s.copy_from_slice(&tm.sx);
            tm.m.copy_from_slice(&tm.ax);
        }
        if fuzzy && key.len() >= 4 && key.len() < 36 {
            // typos rarely hit the first letter, so only scan tokens sharing it
            let k = if key.len() >= 8 { 2 } else { 1 };
            let (flo, fhi) = db.prefix_range(&key[..1]);
            for t in flo..fhi {
                let tok = db.token(t);
                // with one edit allowed and the first letter fixed, one of letters 2-3 must line up
                let near = k > 1 || tok.len() < 3 || tok[1] == key[1] || tok[2] == key[2] || tok[1] == key[2] || tok[2] == key[1];
                if (t < lo || t >= hi) && near && tok.len() + k >= key.len() && prefix_dist(key, tok, k) <= k {
                    db.or_postings(t, &mut tm.s);
                    db.or_areas(t, &mut tm.m);
                }
            }
        }
        for (m, s) in tm.m.iter_mut().zip(&tm.s) {
            *m |= s;
        }
        tm
    }

    pub fn search(&mut self, q: &str, limit: usize, lang: Option<usize>) -> Vec<Hit> {
        let mut toks = tokens(q);
        toks.truncate(12);
        if toks.is_empty() || limit == 0 {
            return Vec::new();
        }
        let n = toks.len();
        let db = self.db;
        let mut qts: Vec<Qt> = toks
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                let numeric = s.as_bytes()[0].is_ascii_digit();
                let mut qt = Qt { numeric, tm: None, pmask: None, wmask: None, house: None, glued: None, s };
                if numeric {
                    let d = qt.s.bytes().take_while(u8::is_ascii_digit).count();
                    if d <= 7 && qt.s.len() - d <= 3 {
                        qt.house = Some((qt.s[..d].parse().unwrap(), qt.s[d..].to_string()));
                    }
                    // "12b3" = house 12B, box 3 typed without a separator
                    let a = qt.s.bytes().skip(d).take_while(u8::is_ascii_alphabetic).count();
                    if d <= 7 && (1..=2).contains(&a) && d + a < qt.s.len() && qt.s.bytes().skip(d + a).all(|c| c.is_ascii_digit()) {
                        qt.glued = Some((qt.s[..d].parse().unwrap(), qt.s[d..d + a].to_string(), qt.s[d + a..].to_string()));
                    }
                    let t = db.lower_bound(qt.s.as_bytes());
                    if t < db.n_tokens && db.token(t) == qt.s.as_bytes() {
                        let mut w = vec![0u64; self.words];
                        db.or_postings(t, &mut w);
                        if any(&w) {
                            qt.wmask = Some(w);
                        }
                        if qt.s.len() == 4 && d == 4 {
                            let mut p = vec![0u64; self.words];
                            db.or_areas(t, &mut p);
                            if any(&p) {
                                qt.pmask = Some(p);
                            }
                        }
                    }
                } else {
                    qt.tm = Some(self.text_mask(&qt.s, qt.s.len() > 1 || i == n - 1, false));
                }
                qt
            })
            .collect();

        let mut interps: Vec<(u32, Vec<Role>)> = Vec::new();
        gen_interps(&qts, 0, None, false, false, 0, &mut Vec::new(), &mut interps);
        interps.sort_by_key(|i| i.0);
        interps.truncate(24);

        if let Some(hits) = self.run(&qts, &interps, limit, lang) {
            return hits;
        }
        // Nothing matched: bring in typo tolerance one step at a time, cheapest guess first.
        // 1. words that match nothing at all, together; 2. the remaining words one by one,
        // starting with the last, which is the one still being typed.
        let fuzzable = |qt: &Qt| !qt.numeric && qt.s.len() >= 4;
        let unknown: Vec<usize> = (0..n).filter(|&i| fuzzable(&qts[i]) && qts[i].tm.as_ref().is_some_and(|tm| !any(&tm.m))).collect();
        let rest: Vec<usize> = (0..n).rev().filter(|&i| fuzzable(&qts[i]) && !unknown.contains(&i)).collect();
        let steps = (!unknown.is_empty()).then_some(unknown).into_iter().chain(rest.into_iter().map(|i| vec![i]));
        for step in steps {
            for i in step {
                qts[i].tm = Some(self.text_mask(&qts[i].s, true, true));
            }
            if let Some(hits) = self.run(&qts, &interps, limit, lang) {
                return hits;
            }
        }
        Vec::new()
    }

    /// Try every reading of the query: the first that explains it fully wins, otherwise the first
    /// that produced anything.
    fn run(&mut self, qts: &[Qt], interps: &[(u32, Vec<Role>)], limit: usize, lang: Option<usize>) -> Option<Vec<Hit>> {
        let mut fallback: Option<Vec<Hit>> = None;
        for (_, roles) in interps {
            let (hits, ok) = self.eval(qts, roles, limit, lang);
            if ok {
                return Some(hits);
            }
            if fallback.is_none() && !hits.is_empty() {
                fallback = Some(hits);
            }
        }
        fallback
    }

    /// Returns (hits, success). Success means the interpretation fully explains the query.
    fn eval(&mut self, qts: &[Qt], roles: &[Role], limit: usize, lang: Option<usize>) -> (Vec<Hit>, bool) {
        let mut cands = std::mem::take(&mut self.cands);
        let r = self.eval_inner(&mut cands, qts, roles, limit, lang);
        self.cands = cands;
        r
    }

    fn eval_inner(&self, cands: &mut Vec<u64>, qts: &[Qt], roles: &[Role], limit: usize, lang: Option<usize>) -> (Vec<Hit>, bool) {
        let db = self.db;
        let mut acc: Vec<u64> = Vec::new();
        let mut and = |m: &[u64]| {
            if acc.is_empty() {
                acc.extend_from_slice(m);
            } else {
                for (a, b) in acc.iter_mut().zip(m) {
                    *a &= b;
                }
            }
        };
        let mut tms: Vec<&Tm> = Vec::new();
        let mut text: Vec<&str> = Vec::new();
        let (mut house, mut boxq): (Option<(u32, String)>, Option<String>) = (None, None);
        for (qt, role) in qts.iter().zip(roles) {
            match role {
                Role::Text => {
                    let tm = qt.tm.as_ref().unwrap();
                    and(&tm.m);
                    tms.push(tm);
                    text.push(&qt.s);
                }
                Role::Postal => and(qt.pmask.as_ref().unwrap()),
                Role::Word => {
                    and(qt.wmask.as_ref().unwrap());
                    text.push(&qt.s);
                }
                Role::House => house = qt.house.clone(),
                Role::Suffix => {
                    if let Some(h) = &mut house {
                        h.1.push_str(&qt.s);
                    }
                }
                Role::HouseBox => {
                    let (n, suf, b) = qt.glued.clone().unwrap();
                    house = Some((n, suf));
                    boxq = Some(b);
                }
                // a box may span several words: "b 1", "0M/H", "2+3"
                Role::Box => boxq.get_or_insert_with(String::new).push_str(&qt.s),
                Role::Skip => {}
            }
        }
        let boxq = boxq.map(|b| norm_box(&b));
        if !any(&acc) {
            return (Vec::new(), false);
        }
        // rank candidate street units
        let docs = db.sec(S_DOCS);
        cands.clear();
        for (w, &bits) in acc.iter().enumerate() {
            let mut b = bits;
            while b != 0 {
                let i = b.trailing_zeros() as usize;
                let bit = 1u64 << i;
                b &= b - 1;
                let d = (w << 6) | i;
                let (mut sc, mut in_street) = (0u32, 0u32);
                for tm in &tms {
                    if tm.sx[w] & bit != 0 {
                        sc += 8;
                        in_street += 1;
                    } else if tm.s[w] & bit != 0 {
                        sc += 4;
                        in_street += 1;
                    } else if tm.ax[w] & bit != 0 {
                        sc += 3;
                    } else {
                        sc += 1;
                    }
                }
                let rec = &docs[d * DOC_REC..];
                sc *= 4;
                if in_street > 0 && in_street >= (rec[35] & 0x7f) as u32 {
                    sc += 2; // the whole street name was typed (verified below for multilingual names)
                }
                let key = (sc as u64) << 22 | (rd32(rec, 8) as u64).min(0x3F_FFFF);
                cands.push(key << 32 | (0xFFFF_FFFF - d as u64));
            }
        }
        // with a house number, look for it in the best-ranked streets only
        let m = if house.is_some() { 128.max(limit) } else { limit };
        if cands.len() > m {
            cands.select_nth_unstable_by(m - 1, |a, b| b.cmp(a));
            cands.truncate(m);
        }
        for c in cands.iter_mut() {
            let d = (0xFFFF_FFFF - (*c & 0xFFFF_FFFF)) as usize;
            if *c & (1 << 55) != 0 && docs[d * DOC_REC + 35] & 0x80 != 0 {
                // names differ in length per language: check that one of them is really covered
                let doc = db.doc(d);
                let full = doc.names.iter().filter(|&&n| n != 0).any(|&n| {
                    let nt = tokens(db.str_at(n));
                    nt.iter().all(|t| text.iter().any(|q| t.starts_with(q)))
                });
                if !full {
                    *c &= !(1 << 55);
                }
            }
        }
        cands.sort_unstable_by(|a, b| b.cmp(a));
        let doc_of = |c: u64| (0xFFFF_FFFF - (c & 0xFFFF_FFFF)) as usize;
        let pick = |d: usize| self.pick_lang(&db.doc(d), &text, lang) as u8;

        let mut hits: Vec<Hit> = Vec::new();
        if let Some((hnum, hsuf)) = &house {
            let mut boxq = boxq;
            for (ext, drop_box) in [(false, false), (false, true), (true, true)] {
                if !hits.is_empty() && drop_box && !ext {
                    continue;
                }
                if drop_box && !ext {
                    if boxq.is_none() {
                        continue;
                    }
                    boxq = None;
                }
                if ext && (!hsuf.is_empty() || hits.len() >= limit) {
                    break;
                }
                for &c in cands.iter().take(if ext { 16 } else { usize::MAX }) {
                    if hits.len() >= limit {
                        break;
                    }
                    let d = doc_of(c);
                    let doc = db.doc(d);
                    if doc.max_hnum < *hnum {
                        continue;
                    }
                    let l = pick(d);
                    self.scan_doc(d, &doc, *hnum, hsuf, boxq.as_deref(), ext, l, limit, &mut hits);
                }
            }
            if hits.len() == 1 && hits[0].level == Level::House && limit > 1 {
                // a single building: list what is inside it
                let h = hits[0].clone();
                let doc = db.doc(h.doc as usize);
                let mut blk = db.block(&doc);
                while let Some(hs) = blk.next_house() {
                    if hs.num == h.hnum && hs.suf == h.hsuf {
                        for _ in 0..hs.n {
                            let a = blk.next_addr();
                            if !matches!(a.boxv, BoxV::None) && hits.len() < limit {
                                hits.push(addr_hit(h.doc, &hs, &a, h.lang));
                            }
                        }
                        break;
                    }
                }
            }
            if !hits.is_empty() {
                return (hits, true);
            }
        }
        for &c in cands.iter().take(limit) {
            let d = doc_of(c);
            hits.push(Hit {
                doc: d as u32,
                level: Level::Street,
                hnum: 0,
                hsuf: String::new(),
                boxn: String::new(),
                id: 0,
                x: 0,
                y: 0,
                pos_ok: false,
                n_boxes: 0,
                lang: pick(d),
            });
        }
        (hits, house.is_none())
    }

    #[allow(clippy::too_many_arguments)]
    fn scan_doc(&self, d: usize, doc: &Doc, hnum: u32, hsuf: &str, boxq: Option<&str>, ext: bool, lang: u8, limit: usize, hits: &mut Vec<Hit>) {
        let mut blk = self.db.block(doc);
        let (lo, hi) = (hnum as u64 * 10, hnum as u64 * 10 + 9);
        while let Some(hs) = blk.next_house() {
            let ok = if ext {
                // 16 -> 160..169, 1600..1699, ...
                let (mut a, mut b, mut m) = (lo, hi, false);
                while a <= hs.num as u64 && a > 0 {
                    if (hs.num as u64) <= b {
                        m = true;
                        break;
                    }
                    a *= 10;
                    b = b * 10 + 9;
                }
                m
            } else {
                if hs.num > hnum {
                    break;
                }
                hs.num == hnum && (hsuf.is_empty() || tokens(hs.suf).concat().starts_with(hsuf))
            };
            if !ok {
                continue;
            }
            if hits.len() >= limit {
                break;
            }
            // "61 0033" may also be a house numbered "61_0033": the extra part is its suffix, not a box
            let suffix_is_box = |bq: &str| hsuf.is_empty() && !hs.suf.is_empty() && norm_box(hs.suf).starts_with(bq);
            if let Some(bq) = boxq.filter(|bq| !suffix_is_box(bq)) {
                let at = hits.len();
                for _ in 0..hs.n {
                    let a = blk.next_addr();
                    let h = addr_hit(d as u32, &hs, &a, lang);
                    if !h.boxn.is_empty() && norm_box(&h.boxn).starts_with(bq) {
                        hits.push(h);
                    }
                }
                hits[at..].sort_by_key(|h| norm_box(&h.boxn) != bq);
                hits.truncate(limit.max(at));
            } else if hs.n == 1 {
                let a = blk.next_addr();
                hits.push(addr_hit(d as u32, &hs, &a, lang));
            } else {
                let mut h: Option<Hit> = None;
                let mut boxes = 0;
                for i in 0..hs.n {
                    let a = blk.next_addr();
                    let plain = matches!(a.boxv, BoxV::None);
                    boxes += !plain as u32;
                    if (i == 0 || plain) && !h.as_ref().is_some_and(|h| h.id != 0) {
                        let mut x = addr_hit(d as u32, &hs, &a, lang);
                        x.level = Level::House;
                        if !plain {
                            x.id = 0;
                            x.boxn.clear();
                        }
                        h = Some(x);
                    }
                }
                let mut h = h.unwrap();
                h.n_boxes = boxes;
                hits.push(h);
            }
        }
    }

    fn pick_lang(&self, doc: &Doc, text: &[&str], pref: Option<usize>) -> usize {
        let mut best = (usize::MAX, -1i32);
        for l in pref.into_iter().chain(LANG_ORDER[doc.region as usize]) {
            if doc.names[l] == 0 {
                continue;
            }
            if doc.names.iter().filter(|&&n| n != 0).count() == 1 {
                return l;
            }
            let nt = tokens(self.db.str_at(doc.names[l]));
            let sc: i32 = text
                .iter()
                .map(|q| {
                    if nt.iter().any(|t| t.starts_with(*q)) {
                        2
                    } else if q.len() >= 4 && q.len() < 36 && nt.iter().any(|t| prefix_dist(q.as_bytes(), t.as_bytes(), 2) <= 2) {
                        1
                    } else {
                        0
                    }
                })
                .sum();
            if sc > best.1 {
                best = (l, sc);
            }
        }
        best.0.min(2)
    }
}

fn addr_hit(doc: u32, hs: &House, a: &AddrRec, lang: u8) -> Hit {
    let boxn = match a.boxv {
        BoxV::None => String::new(),
        BoxV::Num(v) => v.to_string(),
        BoxV::Lit(s) => s.to_string(),
    };
    Hit { doc, level: Level::Address, hnum: hs.num, hsuf: hs.suf.to_string(), boxn, id: a.id, x: a.x, y: a.y, pos_ok: a.pos_ok, n_boxes: 0, lang }
}

/// Enumerate the ways the tokens can be read (street word / postal code / house / box), cheapest first.
#[allow(clippy::too_many_arguments)]
fn gen_interps(
    qts: &[Qt],
    i: usize,
    house_at: Option<usize>,
    has_box: bool,
    box_next: bool,
    cost: u32,
    roles: &mut Vec<Role>,
    out: &mut Vec<(u32, Vec<Role>)>,
) {
    if out.len() >= 200 {
        return;
    }
    if i == qts.len() {
        out.push((cost, roles.clone()));
        return;
    }
    let qt = &qts[i];
    let after_box = roles.last() == Some(&Role::Box);
    let mut go = |r: Role, h: Option<usize>, b: bool, bn: bool, c: u32, out: &mut Vec<(u32, Vec<Role>)>| {
        roles.push(r);
        gen_interps(qts, i + 1, h, b, bn, cost + c, roles, out);
        roles.pop();
    };
    if box_next {
        go(Role::Box, house_at, true, false, 0, out);
        return;
    }
    if after_box && qt.s.len() <= 4 {
        go(Role::Box, house_at, true, false, 1, out); // the box continues
    }
    if qt.numeric {
        let mut n = 0;
        if qt.wmask.is_some() {
            go(Role::Word, house_at, has_box, false, 0, out);
            n += 1;
        }
        if qt.pmask.is_some() {
            go(Role::Postal, house_at, has_box, false, 0, out);
            n += 1;
        }
        if house_at.is_none() && qt.house.is_some() {
            go(Role::House, Some(i), has_box, false, if qt.pmask.is_some() { 3 } else { 1 }, out);
            n += 1;
        }
        if house_at.is_none() && !has_box && qt.glued.is_some() {
            go(Role::HouseBox, Some(i), true, false, 1, out);
            n += 1;
        }
        if house_at.is_some() && !has_box {
            go(Role::Box, house_at, true, false, 1, out);
            n += 1;
        }
        if n == 0 {
            go(Role::Skip, house_at, has_box, false, 3, out);
        }
    } else {
        if house_at.is_some() && !has_box && BOX_WORDS.contains(&qt.s.as_str()) {
            go(Role::Skip, house_at, has_box, i + 1 < qts.len(), 0, out);
        }
        if house_at == Some(i.wrapping_sub(1)) && qt.s.len() == 1 && qts[i - 1].house.as_ref().is_some_and(|h| h.1.is_empty()) {
            go(Role::Suffix, house_at, has_box, false, 0, out);
        }
        go(Role::Text, house_at, has_box, false, if house_at.is_some() && BOX_WORDS.contains(&qt.s.as_str()) { 2 } else { 0 }, out);
    }
}
