//! Turning hits into display labels and JSON.
use crate::db::{LANGS, SOURCES};
use crate::geo;
use crate::search::{Hit, Level, Searcher};
use std::fmt::Write as _;

impl Searcher<'_> {
    pub fn house_label(h: &Hit) -> String {
        if h.hnum == 0 && !h.hsuf.is_empty() {
            h.hsuf.clone()
        } else {
            format!("{}{}", h.hnum, h.hsuf)
        }
    }

    /// "Wetstraat 16 bus 3, 1000 Brussel"
    pub fn label(&self, h: &Hit) -> String {
        let db = self.db;
        let doc = db.doc(h.doc as usize);
        let l = h.lang as usize;
        let mut label = db.str_at(doc.names[l]).to_string();
        if h.level != Level::Street {
            let _ = write!(label, " {}", Self::house_label(h));
            if !h.boxn.is_empty() {
                let _ = write!(label, " {} {}", ["bte", "bus", "Bfk."][l], h.boxn);
            }
        }
        let locality = if doc.pom != 0 { db.pom_name(doc.pom, l, doc.region) } else { db.muni_name(doc.muni, l, doc.region) };
        let _ = write!(label, ", {:04} {}", doc.postal, locality);
        label
    }

    pub fn source(&self, h: &Hit) -> &'static str {
        SOURCES[self.db.doc(h.doc as usize).region as usize]
    }

    pub fn to_json(&self, hits: &[Hit], out: &mut String) {
        let db = self.db;
        out.push('[');
        for (i, h) in hits.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let doc = db.doc(h.doc as usize);
            let l = h.lang as usize;
            let street = db.str_at(doc.names[l]);
            let muni = db.muni_name(doc.muni, l, doc.region);
            let locality = if doc.pom != 0 { db.pom_name(doc.pom, l, doc.region) } else { muni };
            let house = Self::house_label(h);
            let label = self.label(h);
            out.push_str("{\"type\":");
            esc(["street", "house", "address"][h.level as usize], out);
            out.push_str(",\"label\":");
            esc(&label, out);
            out.push_str(",\"street\":");
            esc(street, out);
            if h.level != Level::Street {
                out.push_str(",\"house\":");
                esc(&house, out);
                if !h.boxn.is_empty() {
                    out.push_str(",\"box\":");
                    esc(&h.boxn, out);
                }
            }
            let _ = write!(out, ",\"postal\":\"{:04}\",\"municipality\":", doc.postal);
            esc(muni, out);
            if locality != muni {
                out.push_str(",\"locality\":");
                esc(locality, out);
            }
            let _ = write!(out, ",\"lang\":\"{}\",\"source\":\"{}\",\"street_id\":{}", LANGS[l], SOURCES[doc.region as usize], doc.street_id);
            match h.level {
                Level::Street => {
                    let _ = write!(out, ",\"addresses\":{}", doc.addr_count);
                }
                _ => {
                    if h.id != 0 {
                        let _ = write!(out, ",\"id\":{}", h.id);
                    }
                    if h.n_boxes > 0 {
                        let _ = write!(out, ",\"boxes\":{}", h.n_boxes);
                    }
                    if h.pos_ok {
                        let (lat, lon) = geo::lambert08_to_wgs84(h.x as f64 / 100.0, h.y as f64 / 100.0);
                        let _ = write!(out, ",\"lat\":{lat:.7},\"lon\":{lon:.7}");
                    }
                }
            }
            out.push('}');
        }
        out.push(']');
    }
}

pub fn esc(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
