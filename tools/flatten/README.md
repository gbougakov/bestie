# flatten

One-off exploration tool used to profile the BeSt dumps before designing the index. It streams
one XML file on stdin and writes one TSV row per record.

```sh
unzip -p FlandersAddress20261217.zip | cargo run --release -- address \
  'code/objectIdentifier,houseNumber,boxNumber,hasStreetName/objectIdentifier' > flanders.tsv
```

Columns are paths below the record element; `@name` selects an attribute of the record. Paths that
occur in the data but were not requested are listed on stderr. It is not used by the main program.
