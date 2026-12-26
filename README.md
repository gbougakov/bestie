# bestie

**Fast address autocomplete for Belgium that runs happily on the cheapest server you can rent.**
[See benchmarks](#compared-with-the-official-best-web-api).

A compact, memory-mapped autocomplete index for the Belgian address register
([BeSt Address](https://opendata.bosa.be/)). It turns the official full download into a single
60 MB file and answers free-text address queries in microseconds.

**Try it live: [bestie.werknaam.eu](https://bestie.werknaam.eu/)**

> Written as an experiment with Claude. Provided as is, without warranty; not affiliated with
> BOSA or the regional address registers.

## Demo

https://github.com/user-attachments/assets/46b797d6-b7d1-42bc-9b6a-b5d0f64d70a5

```
$ bestie demo belgium.bestie

 › frankrijklei 5 bus 1010

   Frankrijklei 5 bus 1010, 2000 Antwerpen               id 20545158 · flanders

   1 result in 24 µs (0.024 ms)
```

Typos are forgiven — a misspelled street still lands on the same address:

```
 › frankrjiklei 5 bus 1010

   Frankrijklei 5 bus 1010, 2000 Antwerpen               id 20545158 · flanders

   1 result in 75 µs (0.075 ms)
```

## Quick start

```sh
cargo build --release

# 1. build the index from the official dump (about 7 s)
./target/release/bestie build best-full-latest.zip data/belgium.bestie

# 2. use it
./target/release/bestie demo  data/belgium.bestie                 # interactive terminal search
./target/release/bestie serve data/belgium.bestie 127.0.0.1:8080  # HTTP API + demo page at /
./target/release/bestie query data/belgium.bestie "wetstraat 16 brussel"
./target/release/bestie bench data/belgium.bestie                 # keystroke latency benchmark
```

[`best-full-latest.zip`](https://opendata.bosa.be/download/best/best-full-latest.zip) is the full
download published by BOSA (about 310 MB, refreshed regularly). It is read as is: the nested
per-region zips are not extracted to disk. The data is licensed CC BY 4.0, see [Data](#data).

## HTTP API

A public instance runs at <https://bestie.werknaam.eu/>, for example
[`/search?q=wetstraat+16+1000`](https://bestie.werknaam.eu/search?q=wetstraat+16+1000).

`GET /search?q=<text>&limit=<1..100>&lang=<fr|nl|de>` returns a JSON array, best match first:

```json
[{"type":"address","label":"Frankrijklei 5 bus 1010, 2000 Antwerpen","street":"Frankrijklei",
  "house":"5","box":"1010","postal":"2000","municipality":"Antwerpen","lang":"nl",
  "source":"flanders","street_id":879,"id":20545158,"lat":51.2184624,"lon":4.4160874}]
```

| Field | Meaning |
|---|---|
| `type` | `street` (no house number matched yet), `house` (a building with several boxes) or `address` |
| `label` | Formatted address in the language that matched the query |
| `box` | Box number, when the address has one |
| `id`, `source` | BeSt address identifier and the regional register it comes from; absent on `street` hits |
| `boxes` | Number of boxes in a `house` hit |
| `addresses` | Number of addresses in a `street` hit |
| `lat`, `lon` | ETRS89 / WGS 84, converted from Lambert 2008; absent when the register has no position |
| `locality` | Part of municipality, when it differs from `municipality` (Wallonia) |

`lang` only breaks ties: the language whose street name matches the query wins. `GET /health`
returns `ok`.

Every search response carries `X-Search-Micros`, the time spent in the index alone (also as a
standard `Server-Timing` header), so it can be told apart from network and browser time.

## What queries understand

- Street, house number, box, postal code and municipality in any order; every word is a prefix
  (`av louise 149`, `1000 grand pl 1`, `kerkstr 5 gent`).
- French, Dutch and German names, accent- and case-insensitive.
- House suffixes and boxes, glued or separate: `12b3`, `12b 3`, `12 b bus 3`; boxes with
  spaces or punctuation (`b  1`, `0M/H`, `2+3`) and composite house numbers (`61_0033`).
- Numbers inside street names (`rue du 8 mai 12`).
- Typos, as a fallback when nothing matches exactly: swapped, missing, extra or wrong letters
  (`frankrjiklei`, `franrijklei`). One typo is allowed in words of 4-7 letters, two
  in longer ones; the first letter must be right. This path is slower, about 0.1-0.2 ms.

## Numbers

Measured on an M6 Mac mini with the December 2026 dump.

| | |
|---|---|
| Addresses indexed | 6,665,237 (status `current`) in 147,362 street units |
| Index size | 60.3 MB (9.05 bytes per address); source XML is 13.3 GB |
| Build time | 6.5 s |
| Query latency, one core | p50 9 µs, p99 130 µs, max 234 µs |
| Throughput, one core | about 47,000 queries/s |
| Server memory | about 60 MB (the whole index, mapped up front); 3 MB at start with `--lazy` |

Latency comes from `bestie bench`, which replays every keystroke of typing 3,000 random real
addresses (about 82,000 queries).

### Compared with the official BeSt web API

Both services on one Hetzner VM with 8 vCPU and 16 GB RAM, each measured alone, queried over
localhost with `wrk`, 3,000 real addresses, default settings. Official:
`bosa/opendata-best-webapi:2026-51` (Spring Boot on PostgreSQL/PostGIS).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/bench-throughput-dark.svg">
  <img src="assets/bench-throughput-light.svg" alt="Requests per second at 8 connections: bestie 18,184 to 86,527, official 193 to 1,485" width="760">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/bench-latency-dark.svg">
  <img src="assets/bench-latency-light.svg" alt="99th-percentile response time at 8 connections: bestie 0.25 to 1.25 ms, official 17 to 372 ms" width="760">
</picture>

| | Official | bestie |
|---|---|---|
| Disk | 3.85 GB database (7.5 GB image) | 60 MB index |
| Memory idle / under load | 540 MB / about 2.4 GB, plus 9 GB of file cache | 61 MB / 85 MB |
| Cold start to first answer | 17 s | 0.17 s |
| Exact address, 1 connection | 155 req/s, p50 5.5 ms, p99 40 ms | 5,063 req/s, p50 0.18 ms, p99 0.48 ms |
| Exact address, 8 connections | 1,200 req/s, p50 5.7 ms, p99 39 ms | 56,592 req/s, p50 0.11 ms, p99 0.44 ms |
| Street prefix + postcode, 8 connections | 1,485 req/s, p99 17 ms | 86,527 req/s, p99 0.25 ms |
| Street prefix only, 8 connections | 193 req/s, p99 372 ms | 50,546 req/s, p99 0.53 ms |
| One-typo search, 8 connections | 586 req/s, p99 81 ms | 18,184 req/s, p99 1.3 ms |
| Peak throughput, exact address | 1,275 req/s (16 connections) | 72,419 req/s (16 connections) |
| Exact address found | 99.8% | 99.8% first, 100% in top 10 |

Read this with care:

- The VM meets BOSA's recommended size (7 vCPU, 8 GB), and the official database fits in memory.
  On a 2 vCPU, 4 GB VM it did not: the official API dropped to 80 req/s with a p99 of 303 ms on
  exact addresses, while bestie served 14,555 req/s at a p99 of 0.35 ms.
- The load generator shares the 8 cores with the service, which caps bestie's figures more than
  the official ones.
- The official API does more: lookup by id, reverse geocoding, all statuses and history.
- The official image ships its own database, so the data was not identical: Brussels and Flanders
  matched, Wallonia was four days older (94 addresses apart).

On the small VM (2 vCPU, 4 GB), where the official database has to read from disk:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/bench-constrained-dark.svg">
  <img src="assets/bench-constrained-light.svg" alt="Resource constrained, 2 connections on 2 vCPU and 4 GB: bestie 4,445 to 26,075 requests per second with a 99th percentile of 0.22 to 1.2 ms; official 22 to 200 requests per second with a 99th percentile of 41 to 1,056 ms" width="760">
</picture>

## How it works

The address data is strictly hierarchical, and the index exploits that.

- **Street units.** A unit ("doc") is one street within one postal code and part of municipality.
  Units are sorted by municipality, postal code and part of municipality, so every area name maps
  to a handful of contiguous unit ranges instead of a posting list.
- **Vocabulary.** Street-name words are stored sorted; a prefix is a binary search to a range of
  words, whose posting lists (delta varints, or raw bitmaps for very common words) are merged into
  a bitset over the 147k units. Query words are intersected with plain bitwise AND.
- **Address blocks.** Each unit holds its addresses sorted by house number, suffix and box:
  house numbers as deltas, coordinates as centimetre deltas from the previous address, boxes as
  "previous + 1" where possible, ids as deltas. Roughly 7.5 bytes per address.
- **Query reading.** A word starting with a digit may be a postal code, part of a street name, a
  house number or a box. All plausible readings are tried, cheapest first, and the first one that
  explains the whole query wins.

The file is mapped read-only; there is no parsing step at start-up. `serve` and `demo` touch every
page once when they start (a few milliseconds) so that no query pays for a first-access page
fault; `serve --lazy` skips that and lets memory grow only as pages are used. The exact layout is
documented in [`src/format.rs`](src/format.rs) and the block encoding in
[`src/build.rs`](src/build.rs).

## Layout

```
src/
  main.rs     command-line entry point
  lib.rs      crate root
  build.rs    zip -> index builder            xml.rs     streaming scanner for the dump's XML
  format.rs   file layout, varints            text.rs    tokenising, typo distance
  db.rs       memory-mapped reader, blocks    search.rs  query engine
  output.rs   labels and JSON                 geo.rs     Lambert 2008 -> latitude/longitude
  server.rs   HTTP server                     demo.rs    terminal demo
  bench.rs    keystroke benchmark
assets/demo.html   the page served at /
tools/flatten/     one-off XML -> TSV flattener used to profile the dump
```

## Limitations

- Only addresses with status `current` are indexed. `build --proposed` adds proposed ones (a large
  share of Brussels), without marking which are which. Retired and rejected addresses, version
  identifiers and validity dates are dropped.
- No lookup by BeSt id and no reverse geocoding.
- Ranking is match quality, then street size; there is no notion of the user's location.
- Brussels coordinates are rounded from millimetres to centimetres.
- The XML scanner is written for these dumps, not for XML in general.

## Data

The address data is open data from the Belgian address register (BeSt Address), downloadable at
<https://opendata.bosa.be/download/best/best-full-latest.zip>. It is made available by
Digitaal Vlaanderen (Flemish Region), Paradigm (Brussels-Capital Region) and Service public de
Wallonie (Walloon Region) under the [Creative Commons Attribution 4.0 International](https://creativecommons.org/licenses/by/4.0/)
licence (CC BY 4.0); the full text ships inside the download as `best-ccby-license.docx`.

An index built by bestie is derived from that data, so anything you publish or serve from it
must credit those sources. The data files and built indexes are not part of this repository.

## Licence

The code is released under the [MIT licence](LICENSE), which provides it "as is", without warranty
of any kind and without liability for any damage arising from its use. That covers the program
only; the address data keeps its own CC BY 4.0 licence, described above.
