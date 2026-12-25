//! In-process benchmark: replays the keystrokes of typing real addresses.
use crate::db::Db;
use crate::search::Searcher;
use std::time::Instant;

/// Simulates typing: for random real addresses, runs a query after every keystroke.
pub fn run(db: &Db, samples: usize) -> std::io::Result<()> {
    let mut s = Searcher::new(db);
    let mut rng = 0x9E3779B97F4A7C15u64;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut queries: Vec<String> = Vec::new();
    let mut finals: Vec<(String, u32)> = Vec::new();
    for k in 0..samples {
        let d = (next() % db.n_docs as u64) as usize;
        let doc = db.doc(d);
        let mut blk = db.block(&doc);
        let skip = next() % doc.addr_count.min(40) as u64;
        let mut house = blk.next_house().unwrap();
        for _ in 0..skip {
            match blk.next_house() {
                Some(h) => house = h,
                None => break,
            }
        }
        let name = db.str_at(doc.names.into_iter().find(|&n| n != 0).unwrap());
        let hits = s.search(&format!("{:04} {}", doc.postal, name), 1, None);
        let mut j = String::new();
        s.to_json(&hits, &mut j);
        let muni = j.split("\"municipality\":\"").nth(1).and_then(|x| x.split('"').next()).unwrap_or("").to_string();
        let full = match k % 3 {
            0 => format!("{} {} {}", name, house.num, muni),
            1 => format!("{} {}, {:04} {}", name, house.num, doc.postal, muni),
            _ => format!("{:04} {} {}", doc.postal, name, house.num),
        };
        for (i, _) in full.char_indices().skip(1) {
            queries.push(full[..i].to_string());
        }
        finals.push((full.clone(), d as u32));
        queries.push(full);
    }
    let mut times: Vec<(u64, usize)> = Vec::with_capacity(queries.len());
    let t0 = Instant::now();
    let mut total_hits = 0;
    for q in &queries {
        let t = Instant::now();
        total_hits += s.search(q, 10, None).len();
        times.push((t.elapsed().as_nanos() as u64, q.chars().count()));
    }
    let wall = t0.elapsed().as_secs_f64();
    let mut slow: Vec<(u64, &String)> = times.iter().zip(&queries).map(|(t, q)| (t.0, q)).collect();
    slow.sort_unstable_by(|a, b| b.cmp(a));
    for (t, q) in slow.iter().step_by(slow.len() / 400).take(12) {
        eprintln!("  slow sample {:7.1} µs  {q:?}", *t as f64 / 1000.0);
    }
    let pct = |v: &mut Vec<u64>, p: f64| {
        v.sort_unstable();
        v[((v.len() - 1) as f64 * p) as usize] as f64 / 1000.0
    };
    let mut all: Vec<u64> = times.iter().map(|t| t.0).collect();
    println!(
        "{} keystroke queries, {:.0} queries/s on one core, {:.1} hits/query",
        queries.len(),
        queries.len() as f64 / wall,
        total_hits as f64 / queries.len() as f64
    );
    println!(
        "latency µs   p50 {:8.1}   p90 {:8.1}   p99 {:8.1}   p99.9 {:8.1}   max {:8.1}",
        pct(&mut all, 0.5),
        pct(&mut all, 0.9),
        pct(&mut all, 0.99),
        pct(&mut all, 0.999),
        pct(&mut all, 1.0)
    );
    for (a, b) in [(1, 1), (2, 2), (3, 3), (4, 6), (7, 12), (13, 999)] {
        let mut v: Vec<u64> = times.iter().filter(|t| t.1 >= a && t.1 <= b).map(|t| t.0).collect();
        if !v.is_empty() {
            println!("  {:>2}-{:<3} chars  p50 {:8.1}   p99 {:8.1}   max {:8.1}", a, b, pct(&mut v, 0.5), pct(&mut v, 0.99), pct(&mut v, 1.0));
        }
    }
    // accuracy: does the complete query return the address's own street unit first?
    let (mut top1, mut any10) = (0, 0);
    for (q, d) in &finals {
        let hits = s.search(q, 10, None);
        top1 += hits.first().is_some_and(|h| h.doc == *d) as usize;
        any10 += hits.iter().any(|h| h.doc == *d) as usize;
    }
    println!(
        "full-address queries: {:.1}% correct street unit at rank 1, {:.1}% in top 10",
        top1 as f64 * 100.0 / finals.len() as f64,
        any10 as f64 * 100.0 / finals.len() as f64
    );
    Ok(())
}
