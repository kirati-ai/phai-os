# tools/ucd: how src/ucd_tables.rs is made

`src/ucd_tables.rs` holds Unicode's character properties as runs (src/ucd.rs reads them). It was made on
2026-12-17 from Unicode 18.0's data as ICU4X's compiled data has it (icu_properties_data and
icu_normalizer_data 2.4.0, already in the cargo cache: nothing downloaded), by two steps outside the
workspace:

1. `main.rs` (its manifest is `Cargo.toml.txt`: copy both into an empty folder as `Cargo.toml` and
   `src/main.rs`, then `cargo build --offline`) prints one property's runs: `ucdgen lb|gcb|ea|gc|incb|sc|ep|di|mir|ccc|dec|jt|jg|insc`
   into `out/NAME.txt`.
2. `python gen.py PATH/src/ucd_tables.rs` writes the tables from `out/`.

The program is only the reader of the data; no ICU code is in phai-font. For a newer Unicode, take the
newer data the same way, and the newer LineBreakTest.txt and GraphemeBreakTest.txt into tests/unicode
(their notes after `#` left out): `cargo test -p phai-font --test unicode` must pass in full.
