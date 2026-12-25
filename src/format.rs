//! On-disk layout shared by the builder and the reader. Everything is little-endian.
//!
//! header: MAGIC, n_docs u32, n_tokens u32, n_munis u32, n_poms u32, n_addrs u64, then NSEC x (offset u64, len u64)
//! A "doc" is one (street, postal code, part-of-municipality) unit. Docs are sorted by
//! (municipality, postal, part-of-municipality) so that every area name maps to a few doc *ranges*.

pub const MAGIC: [u8; 8] = *b"BESTAC02";
pub const NSEC: usize = 12;
pub const S_MUNIS: usize = 0; // MUNI_REC each: nis u32, name offsets [fr, nl, de] u32
pub const S_POMS: usize = 1; // POM_REC each: name offsets [fr, nl, de]; index 0 = none
pub const S_DOCS: usize = 2; // DOC_REC each
pub const S_STRINGS: usize = 3; // u8 len + utf8; referenced as offset+1 (0 = none)
pub const S_VOC_OFF: usize = 4; // u32[n_tokens+1] into S_VOC_BYTES; tokens sorted bytewise
pub const S_VOC_BYTES: usize = 5;
pub const S_POST_OFF: usize = 6; // u32[n_tokens+1] into S_POST_BYTES; top bit set = that list is a raw bitmap, else delta varints
pub const S_POST_BYTES: usize = 7;
pub const S_AREA_OFF: usize = 8; // u32[n_tokens+1] index into S_AREA_RANGES
pub const S_AREA_RANGES: usize = 9; // (start u32, end u32) doc ranges
pub const S_BLOCKS: usize = 10; // per-doc address blocks, see build::encode_block
pub const S_PFX1: usize = 11; // 36 doc bitmaps: union of street postings for every token starting with 0-9, a-z
pub const POST_BITMAP: u32 = 1 << 31;
pub const HEADER_LEN: usize = 8 + 16 + 8 + NSEC * 16;
pub const DOC_REC: usize = 36;
pub const MUNI_REC: usize = 16;
pub const POM_REC: usize = 12;

#[inline]
pub fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[inline(always)]
pub fn get_varint(b: &[u8], p: &mut usize) -> u64 {
    let mut v = 0u64;
    let mut s = 0;
    loop {
        let x = b[*p];
        *p += 1;
        v |= ((x & 0x7f) as u64) << s;
        if x < 0x80 {
            return v;
        }
        s += 7;
    }
}

#[inline]
pub fn zz(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}
#[inline]
pub fn unzz(u: u64) -> i64 {
    ((u >> 1) as i64) ^ -((u & 1) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_roundtrip() {
        let mut buf = Vec::new();
        let vals = [0u64, 1, 127, 128, 16383, 16384, u32::MAX as u64, u64::MAX];
        for &v in &vals {
            put_varint(&mut buf, v);
        }
        let mut p = 0;
        for &v in &vals {
            assert_eq!(get_varint(&buf, &mut p), v);
        }
        assert_eq!(p, buf.len());
    }

    #[test]
    fn zigzag_roundtrip() {
        for v in [0i64, 1, -1, 63, -64, 1 << 40, -(1 << 40)] {
            assert_eq!(unzz(zz(v)), v);
        }
        assert!(zz(-1) < zz(2));
    }
}
