//! Command-line entry point.
use bestie::db::{Db, LANGS};
use bestie::search::Searcher;
use std::time::Instant;

const USAGE: &str = "\
usage:
  bestie build <best-full-latest.zip> <out.bestie> [--proposed]   build the index from the BeSt full download
  bestie demo  <index>                                            interactive terminal search
  bestie serve <index> [addr:port] [--lazy]                       HTTP server (default 127.0.0.1:8080)
  bestie query <index> <text> [--limit N] [--lang fr|nl|de]       one query, JSON to stdout
  bestie bench <index> [samples]                                  keystroke latency benchmark";

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    match args.first().map(String::as_str) {
        Some("build") if args.len() >= 3 => bestie::build::build(&args[1], &args[2], args.iter().any(|a| a == "--proposed")),
        Some("demo") if args.len() >= 2 => {
            let db = Db::open(&args[1])?;
            db.warm();
            bestie::demo::run(&db)
        }
        Some("serve") if args.len() >= 2 => {
            let db = Db::open(&args[1])?;
            if !args.iter().any(|a| a == "--lazy") {
                db.warm();
            }
            let addr = args.iter().skip(2).find(|a| !a.starts_with("--")).map_or("127.0.0.1:8080", String::as_str);
            bestie::server::serve(std::sync::Arc::new(db), addr)
        }
        Some("query") if args.len() >= 3 => {
            let db = Db::open(&args[1])?;
            let mut s = Searcher::new(&db);
            let limit = flag("--limit").and_then(|v| v.parse().ok()).unwrap_or(10);
            let lang = flag("--lang").and_then(|v| LANGS.iter().position(|l| *l == v));
            let t = Instant::now();
            let hits = s.search(&args[2], limit, lang);
            let dt = t.elapsed();
            let mut json = String::new();
            s.to_json(&hits, &mut json);
            println!("{}", json.replace("},{", "},\n {"));
            eprintln!("{} hits in {:.1} µs", hits.len(), dt.as_secs_f64() * 1e6);
            Ok(())
        }
        // undocumented helper: time each given query, cold (first run after mapping) and warm
        Some("time") if args.len() >= 3 => {
            let db = Db::open(&args[1])?;
            if std::env::var_os("WARM").is_some() {
                db.warm();
            }
            let mut s = Searcher::new(&db);
            for q in &args[2..] {
                let mut t: Vec<f64> = (0..201)
                    .map(|_| {
                        let t = Instant::now();
                        std::hint::black_box(s.search(q, 12, None));
                        t.elapsed().as_secs_f64() * 1e6
                    })
                    .collect();
                let first = t[0];
                t.sort_by(f64::total_cmp);
                println!("{:>9.1} µs first  {:>8.1} µs median  {:>8.1} µs max   {q:?}", first, t[100], t[200]);
            }
            Ok(())
        }
        Some("bench") if args.len() >= 2 => bestie::bench::run(&Db::open(&args[1])?, args.get(2).and_then(|v| v.parse().ok()).unwrap_or(3000)),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2)
        }
    }
}
