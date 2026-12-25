//! Read side of the index: the memory-mapped file, street-unit records and address-block decoding.
use crate::format::*;
use memmap2::Mmap;
use std::io;

pub struct Db {
    map: Mmap,
    sec: [(usize, usize); NSEC],
    pub n_docs: usize,
    pub n_tokens: usize,
    pub n_addrs: u64,
}

#[derive(Clone, Copy)]
pub struct Doc {
    pub street_id: u32,
    pub block_off: u32,
    pub addr_count: u32,
    pub max_hnum: u32,
    pub names: [u32; 3],
    pub muni: u16,
    pub postal: u16,
    pub pom: u16,
    pub region: u8,
}

#[inline(always)]
pub(crate) fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
#[inline(always)]
fn rd16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}

pub(crate) const LANG_ORDER: [[usize; 3]; 3] = [[0, 1, 2], [1, 0, 2], [0, 2, 1]]; // per region: Brussels, Flanders, Wallonia
pub const LANGS: [&str; 3] = ["fr", "nl", "de"];
pub(crate) const SOURCES: [&str; 3] = ["brussels", "flanders", "wallonia"];

impl Db {
    pub fn open(path: &str) -> io::Result<Db> {
        let f = std::fs::File::open(path)?;
        let map = unsafe { Mmap::map(&f)? };
        if map.len() < HEADER_LEN || map[..8] != MAGIC {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not a bestie index file"));
        }
        let mut sec = [(0usize, 0usize); NSEC];
        for (i, s) in sec.iter_mut().enumerate() {
            let o = 32 + i * 16;
            let rd = |o: usize| u64::from_le_bytes(map[o..o + 8].try_into().unwrap()) as usize;
            *s = (rd(o), rd(o + 8));
            if s.0 + s.1 > map.len() || s.0 % 8 != 0 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "corrupt section table"));
            }
        }
        Ok(Db { n_docs: rd32(&map, 8) as usize, n_tokens: rd32(&map, 12) as usize, n_addrs: u64::from_le_bytes(map[24..32].try_into().unwrap()), sec, map })
    }
    /// Touch every page of the index so that no query pays for a first-access page fault.
    /// Costs a few milliseconds and makes the whole file count towards resident memory.
    pub fn warm(&self) {
        let mut sum = 0u64;
        for i in (0..self.map.len()).step_by(4096) {
            sum = sum.wrapping_add(self.map[i] as u64);
        }
        std::hint::black_box(sum);
    }

    pub fn file_len(&self) -> usize {
        self.map.len()
    }
    #[inline(always)]
    pub(crate) fn sec(&self, i: usize) -> &[u8] {
        let (o, l) = self.sec[i];
        &self.map[o..o + l]
    }
    #[inline(always)]
    pub(crate) fn u32s(&self, i: usize) -> &[u32] {
        let s = self.sec(i);
        // sections are 8-byte aligned in a page-aligned mapping; the format is little-endian
        unsafe { std::slice::from_raw_parts(s.as_ptr() as *const u32, s.len() / 4) }
    }
    #[inline]
    pub fn doc(&self, d: usize) -> Doc {
        let b = &self.sec(S_DOCS)[d * DOC_REC..(d + 1) * DOC_REC];
        Doc {
            street_id: rd32(b, 0),
            block_off: rd32(b, 4),
            addr_count: rd32(b, 8),
            max_hnum: rd32(b, 12),
            names: [rd32(b, 16), rd32(b, 20), rd32(b, 24)],
            muni: rd16(b, 28),
            postal: rd16(b, 30),
            pom: rd16(b, 32),
            region: b[34],
        }
    }
    pub fn str_at(&self, off1: u32) -> &str {
        if off1 == 0 {
            return "";
        }
        let s = self.sec(S_STRINGS);
        let o = off1 as usize - 1;
        let l = s[o] as usize;
        unsafe { std::str::from_utf8_unchecked(&s[o + 1..o + 1 + l]) }
    }
    #[inline]
    pub(crate) fn token(&self, i: usize) -> &[u8] {
        let o = self.u32s(S_VOC_OFF);
        &self.sec(S_VOC_BYTES)[o[i] as usize..o[i + 1] as usize]
    }
    pub(crate) fn lower_bound(&self, key: &[u8]) -> usize {
        let (mut lo, mut hi) = (0, self.n_tokens);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.token(mid) < key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
    /// Range of vocabulary entries that start with `key`.
    pub(crate) fn prefix_range(&self, key: &[u8]) -> (usize, usize) {
        let lo = self.lower_bound(key);
        let (mut a, mut b) = (lo, self.n_tokens);
        while a < b {
            let mid = (a + b) / 2;
            if self.token(mid).starts_with(key) {
                a = mid + 1;
            } else {
                b = mid;
            }
        }
        (lo, a)
    }
    pub(crate) fn or_postings(&self, t: usize, bits: &mut [u64]) {
        let o = self.u32s(S_POST_OFF);
        let b = &self.sec(S_POST_BYTES)[(o[t] & !POST_BITMAP) as usize..(o[t + 1] & !POST_BITMAP) as usize];
        if o[t] & POST_BITMAP != 0 {
            or_bytes(b, bits);
            return;
        }
        let (mut p, mut d) = (0usize, 0u32);
        while p < b.len() {
            d += get_varint(b, &mut p) as u32;
            bits[(d >> 6) as usize] |= 1 << (d & 63);
        }
    }
    pub(crate) fn or_areas(&self, t: usize, bits: &mut [u64]) {
        let o = self.u32s(S_AREA_OFF);
        let r = self.u32s(S_AREA_RANGES);
        for i in o[t] as usize..o[t + 1] as usize {
            let (a, b) = (r[2 * i] as usize, r[2 * i + 1] as usize);
            let (wa, wb) = (a >> 6, (b - 1) >> 6);
            let (ma, mb) = (!0u64 << (a & 63), !0u64 >> (63 - ((b - 1) & 63)));
            if wa == wb {
                bits[wa] |= ma & mb;
            } else {
                bits[wa] |= ma;
                bits[wa + 1..wb].fill(!0);
                bits[wb] |= mb;
            }
        }
    }
    pub(crate) fn muni_name(&self, idx: u16, lang: usize, region: u8) -> &str {
        let b = &self.sec(S_MUNIS)[idx as usize * MUNI_REC..];
        std::iter::once(lang).chain(LANG_ORDER[region as usize]).map(|l| rd32(b, 4 + l * 4)).find(|&o| o != 0).map_or("", |o| self.str_at(o))
    }
    pub(crate) fn pom_name(&self, idx: u16, lang: usize, region: u8) -> &str {
        let b = &self.sec(S_POMS)[idx as usize * POM_REC..];
        std::iter::once(lang).chain(LANG_ORDER[region as usize]).map(|l| rd32(b, l * 4)).find(|&o| o != 0).map_or("", |o| self.str_at(o))
    }
    pub fn block(&self, doc: &Doc) -> Block<'_> {
        Block::new(&self.sec(S_BLOCKS)[doc.block_off as usize..], doc.addr_count)
    }
}

pub struct Block<'a> {
    b: &'a [u8],
    p: usize,
    left: u32,
    in_house: u32,
    hnum: u32,
    id: i64,
    x: i32,
    y: i32,
    boxnum: Option<u32>,
}
pub struct House<'a> {
    pub num: u32,
    pub suf: &'a str,
    pub n: u32,
}
#[derive(Clone, Copy)]
pub enum BoxV<'a> {
    None,
    Num(u32),
    Lit(&'a str),
}
pub struct AddrRec<'a> {
    pub id: u32,
    pub x: i32,
    pub y: i32,
    pub pos_ok: bool,
    pub boxv: BoxV<'a>,
}

impl<'a> Block<'a> {
    /// `bytes` starts at the block; `addr_count` is the number of addresses it holds.
    pub fn new(bytes: &'a [u8], addr_count: u32) -> Self {
        Block { b: bytes, p: 0, left: addr_count, in_house: 0, hnum: 0, id: 0, x: 0, y: 0, boxnum: None }
    }

    /// Next house; any addresses of the previous house that were not read are skipped.
    #[inline]
    pub fn next_house(&mut self) -> Option<House<'a>> {
        while self.in_house > 0 {
            self.next_addr();
        }
        if self.left == 0 {
            return None;
        }
        let v = get_varint(self.b, &mut self.p);
        self.hnum += (v >> 2) as u32;
        let mut suf = "";
        if v & 2 != 0 {
            let l = self.b[self.p] as usize;
            suf = unsafe { std::str::from_utf8_unchecked(&self.b[self.p + 1..self.p + 1 + l]) };
            self.p += 1 + l;
        }
        let n = if v & 1 != 0 { get_varint(self.b, &mut self.p) as u32 + 2 } else { 1 };
        self.in_house = n;
        self.left -= n;
        self.boxnum = None;
        Some(House { num: self.hnum, suf, n })
    }
    #[inline]
    pub fn next_addr(&mut self) -> AddrRec<'a> {
        self.in_house -= 1;
        let head = get_varint(self.b, &mut self.p);
        self.id += unzz(head >> 4);
        let boxv = match head & 3 {
            0 => {
                self.boxnum = None;
                BoxV::None
            }
            1 => {
                let v = self.boxnum.unwrap_or(0) + 1;
                self.boxnum = Some(v);
                BoxV::Num(v)
            }
            3 => {
                let v = get_varint(self.b, &mut self.p) as u32;
                self.boxnum = Some(v);
                BoxV::Num(v)
            }
            _ => {
                let l = self.b[self.p] as usize;
                let s = unsafe { std::str::from_utf8_unchecked(&self.b[self.p + 1..self.p + 1 + l]) };
                self.p += 1 + l;
                self.boxnum = None;
                BoxV::Lit(s)
            }
        };
        let pk = (head >> 2) & 3;
        if pk == 0 {
            self.x += unzz(get_varint(self.b, &mut self.p)) as i32;
            self.y += unzz(get_varint(self.b, &mut self.p)) as i32;
        }
        AddrRec { id: self.id as u32, x: self.x, y: self.y, pos_ok: pk != 2, boxv }
    }
}

pub(crate) fn or_bytes(b: &[u8], bits: &mut [u64]) {
    for (w, c) in bits.iter_mut().zip(b.as_chunks::<8>().0) {
        *w |= u64::from_le_bytes(*c);
    }
}
