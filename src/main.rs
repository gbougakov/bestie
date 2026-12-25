//! Command-line entry point.
use bestie::db::{Db, LANGS};
use bestie::search::Searcher;
use std::time::Instant;

const USAGE: &str = "\
usage:
  bestie build <best-full-latest.zip> <out.bestie> [--proposed]   build the index from the BeSt full download
  bestie demo  <index>                                            interactive terminal search
  bestie serve <index> [addr:port]                                HTTP server (default 127.0.0.1:8080)
  bestie query <index> <text> [--limit N] [--lang fr|nl|de]       one query, JSON to stdout
  bestie bench <index> [samples]                                  keystroke latency benchmark";

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    match args.first().map(String::as_str) {
        Some("build") if args.len() >= 3 => bestie::build::build(&args[1], &args[2], args.iter().any(|a| a == "--proposed")),
        Some("demo") if args.len() >= 2 => bestie::demo::run(&Db::open(&args[1])?),
        Some("serve") if args.len() >= 2 => {
            bestie::server::serve(std::sync::Arc::new(Db::open(&args[1])?), args.get(2).map_or("127.0.0.1:8080", String::as_str))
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
        Some("bench") if args.len() >= 2 => bestie::bench::run(&Db::open(&args[1])?, args.get(2).and_then(|v| v.parse().ok()).unwrap_or(3000)),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2)
        }
    }
}
