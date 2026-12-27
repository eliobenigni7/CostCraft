# Embedded storage for 6 million lines a year

Research for [issue #5](https://github.com/eliobenigni7/CostCraft/issues/5). Checked on 2026-12-27. This is a paper comparison: nothing was built or benchmarked. Figures are marked **sourced** or **estimate**.

## Answer

Keep the ZIP package. Store one immutable table part per source table and month, as an uncompressed ZIP entry that is compressed internally. Measure three options:

1. **Parquet parts in the ZIP** (`parquet` 60.3.0). It has the strongest paper case: exact decimals, published sizes near 25-30 bytes a line, column and page skipping, monthly releases, and a format other tools can read. Use LZ4_RAW or GZIP, because its Zstandard codec is C code.
2. **A small CostCraft column encoding in the same ZIP.** Our code would be entirely safe Rust, with every count checked before allocation. Measure it to learn whether Parquet's dependency tree and open panic bugs are worth avoiding. The cost is owning a file format permanently.
3. **SQLite as the whole file** (`rusqlite` 0.44.0, bundled). This is the control. It is the only one of the three that saves a change without rewriting the history. It is C code, and probably about three times larger.

The container matters as much as the encoding. ProcessCraft's save path cannot be reused unchanged: it is capped at 128 MiB and holds the whole file in memory.

## Size arithmetic

TPC-H `lineitem` is a useful stand-in: 6,001,215 rows at scale factor 1 (**sourced**, [TPC-H 3.0.1, table 3](https://www.tpc.org/tpc_documents_current_versions/pdf/tpc-h_v3.0.1.pdf)), with keys, amounts, dates, codes and a comment. DuckDB published these `lineitem` sizes: CSV 0.72 GB, Parquet Snappy 0.18 GB, Parquet Zstandard 0.15 GB (**sourced**, [DuckDB, 2022](https://duckdb.org/2022/10/28/lightweight-compression.html)). That page does not state the scale factor; the CSV size implies 1.

| Quantity | Estimate | Arithmetic |
| --- | --- | --- |
| Parquet, per line | 25-30 bytes | 0.15 to 0.18 GB / 6.0 M |
| Parquet, one month | 12.5-15 MB | 500,000 × 25 to 30 |
| Parquet, five years | 0.75-0.9 GB | 30 M × 25 to 30 |
| SQLite, per line | about 80 bytes | 55 of values (codes as integers, 27-byte comment) + 24 of record header, row id and cell pointer |
| SQLite, one year | about 0.48 GB, no secondary index | 6 M × 80 |
| Working columns in memory, one month | 20 MB | 500,000 × (8-byte amount + eight 4-byte codes) |

Real ledger text may compress better or worse than TPC-H comments.

## Comparison

"In ZIP" means reading selected parts without unpacking.

| | Parquet | Own encoding | SQLite | redb | DuckDB | Vortex | Arrow IPC |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Version | 60.3.0 | none | rusqlite 0.44.0 | 5.0.1 | 1.20001.0 | 0.99.0 | 60.3.0 |
| Exact decimals | Yes | Scaled integers | Scaled integers only | Scaled integers | Up to 38 digits | Yes | Yes |
| Size | Small | Near Parquet (estimate) | About 3× Parquet (estimate) | Large, no compression | Small | Similar to Parquet (project claim) | Larger (estimate) |
| Full scan of few columns | Good | Good | Reads whole rows | Reads whole rows | Good | Good | Good |
| Point lookup | One page per column | One block per column | Best | Best | Good | Good | One batch |
| In ZIP | Yes, stored entry | Yes, stored entry | No: unpack or load all | Possible through a backend | No: unpack | Not checked | Yes, stored entry |
| Save | New package, renamed | New package, renamed | In-place transaction | In-place transaction | In-place transaction | New package, renamed | New package, renamed |
| Native code | None with the right features | None | C | None | C++ | C with default features | None without `zstd` |
| `unsafe` in dependencies | Some | Only the codec | All of SQLite | Some | All of DuckDB | Heavy | Heavy |
| WebAssembly | Built in CI | Yes | Yes | Not confirmed | Not confirmed | Has a test crate | Not checked |
| Licence | Apache-2.0 | Ours | MIT, public domain | MIT or Apache-2.0 | MIT | Apache-2.0 | Apache-2.0 |

Versions and licences come from crates.io: [parquet](https://crates.io/crates/parquet), [rusqlite](https://crates.io/crates/rusqlite), [redb](https://crates.io/crates/redb), [duckdb](https://crates.io/crates/duckdb), [vortex](https://crates.io/crates/vortex), [arrow-ipc](https://crates.io/crates/arrow-ipc). SQLite itself is [public domain](https://www.sqlite.org/copyright.html).

## Findings

### The ZIP container

- **Random access works for stored entries only.** The `zip` crate offers a seekable entry reader and rejects compressed entries ([source](https://github.com/zip-rs/zip2/blob/v9.10.1/src/read/zip_archive.rs#L862-L885)). Parquet reads through a [`ChunkReader`](https://github.com/apache/arrow-rs/blob/60.3.0/parquet/src/file/reader.rs) trait that asks for byte ranges, so a small adapter can map it to a stored entry.
- **Seeking bypasses the ZIP checksum**, which covers the whole entry. Enable Parquet's [`crc` feature](https://github.com/apache/arrow-rs/blob/60.3.0/parquet/README.md), or store block checksums in our own encoding.
- **Appending in place is not a safe save.** `new_append` [overwrites the existing central directory](https://github.com/zip-rs/zip2/blob/v9.10.1/src/write.rs#L411-L417), so a crash can lose the index. Write a new package and rename it.
- **Therefore every save copies the history.** For 0.9 GB, writing alone takes about 1.8 s at 500 MB/s, or 9 s at 100 MB/s (**estimate**; the speeds are assumptions). Stored parts are copied, not recompressed.
- Because source months never change, recovery snapshots between saves need only the small JSON model and any unsaved import.

ProcessCraft sets the package shape, but its code has three limits here:

- A [128 MiB ZIP limit and 256 MiB expanded limit](https://github.com/eliobenigni7/ProcessCraft/blob/5d7313da2d13598d1a7e06575638e3f706c71d15/crates/processcraft-io/src/native.rs#L27-L31). At 25 bytes a line, 128 MiB holds about 5.4 million lines, less than a year.
- [`WriterSession`](https://github.com/eliobenigni7/ProcessCraft/blob/5d7313da2d13598d1a7e06575638e3f706c71d15/crates/processcraft-io/src/save.rs) keeps the previous file in memory, takes the new one as a byte slice, and rereads the target twice and the stage once. At 0.9 GB that is at least 1.8 GB of memory and 3.6 GB of disk traffic per save (**estimate**: 2 × 0.9 and 4 × 0.9).
- The loader decompresses every entry up front.

### What craft-libs offers

At commit [`a51ff125`](https://github.com/storytold/craft-libs/tree/a51ff1259a1b78123af5d9b2ba1c9c469309a1f8):

- [`craft-zip`](https://github.com/storytold/craft-libs/blob/a51ff1259a1b78123af5d9b2ba1c9c469309a1f8/crates/zip/README.md): bounded indexing, streaming entry reads, ZIP64 and a deterministic streaming writer. Its [entry reader](https://github.com/storytold/craft-libs/blob/a51ff1259a1b78123af5d9b2ba1c9c469309a1f8/crates/zip/src/seekable.rs) implements `Read` but not `Seek`, so random access needs an upstream addition or a direct use of `zip`.
- [`craft-atomic`](https://github.com/storytold/craft-libs/blob/a51ff1259a1b78123af5d9b2ba1c9c469309a1f8/crates/atomic/README.md): streamed staging, flush, rename and orphan cleanup. This removes the in-memory save.
- [`craft-pcraft-bundle`](https://github.com/storytold/craft-libs/blob/a51ff1259a1b78123af5d9b2ba1c9c469309a1f8/crates/pcraft-bundle/src/lib.rs): content-addressed Zstandard objects inside a ZIP, using pure-Rust `ruzstd`. A good pattern for immutable parts.
- [`craft-sqlite`](https://github.com/storytold/craft-libs/blob/a51ff1259a1b78123af5d9b2ba1c9c469309a1f8/docs/sqlite-reader-parity.md): helpers for decoding SQLite pages. It is not a database engine. [`craft-table`](https://github.com/storytold/craft-libs/blob/a51ff1259a1b78123af5d9b2ba1c9c469309a1f8/crates/table/README.md) is only spreadsheet widgets.
- There is no columnar crate, and no Arrow or Parquet in the lock file. There is a precedent for bundled SQLite in [`craft-media-catalog`](https://github.com/storytold/craft-libs/blob/a51ff1259a1b78123af5d9b2ba1c9c469309a1f8/crates/media-catalog/Cargo.toml).

### Parquet

- **Decimals:** the `DECIMAL` type stores a scaled integer, in `INT64` up to 18 digits and in fixed-length bytes beyond ([format](https://github.com/apache/parquet-format/blob/master/LogicalTypes.md#decimal)). Prefer `INT64`: it can use delta packing.
- **Encoding defaults need changing.** The writer defaults to no compression and format 1.0 ([source](https://github.com/apache/arrow-rs/blob/60.3.0/parquet/src/file/properties.rs#L18-L36)). Version 2.0 [falls back to delta encodings](https://github.com/apache/arrow-rs/blob/60.3.0/parquet/src/column/writer/mod.rs#L1990-L1999) instead of plain values.
- **Access:** readers can select row groups, columns and rows, and [`RowSelection`](https://docs.rs/parquet/latest/parquet/arrow/arrow_reader/struct.RowSelection.html) skips pages. Pages default to at most 20,000 rows, so tracing one line decodes at most that many values per requested column.
- **Memory:** the writer [buffers one encoded row group](https://github.com/apache/arrow-rs/blob/60.3.0/parquet/src/arrow/arrow_writer/mod.rs). A month fits in one default group of 1,048,576 rows, so about 15 MB plus dictionaries (**estimate**).
- **Pure Rust needs care.** The `zstd` feature [compiles C](https://github.com/apache/arrow-rs/issues/12775). Its new Rust backend is [experimental](https://github.com/gyscos/zstd-rs#using-the-rust-port-of-zstd), still needs a C compiler on x86-64 Unix, and does not build for `wasm32-unknown-unknown`. Disable default features and use `lz4`, or `flate2` with `flate2-rust_backend`.
- **Hostile input is the main weakness.** The project treats panics on malformed files as [bugs, not vulnerabilities](https://github.com/apache/arrow-rs/blob/main/SECURITY.md). Open examples cover [offset indexes](https://github.com/apache/arrow-rs/issues/12870) and [dictionary pages](https://github.com/apache/arrow-rs/issues/12498), and [fuzz coverage](https://github.com/apache/arrow-rs/issues/9742) is still an open request. The page reader also [reserves the declared page size](https://github.com/apache/arrow-rs/blob/60.3.0/parquet/src/file/serialized_reader.rs#L446), a 32-bit value from the file, so a tiny page can request up to 2 GiB. Our reader would need its own preflight and panic isolation.
- **Maintenance:** [monthly releases](https://github.com/apache/arrow-rs#release-versioning-and-schedule), with breaking majors roughly quarterly. The file format is separate from the crate API.
- **WebAssembly:** CI [builds the crate for `wasm32-unknown-unknown`](https://github.com/apache/arrow-rs/blob/60.3.0/.github/workflows/parquet.yml).

### Own column encoding

A minimal design is fixed blocks of rows, with dictionary codes for text and delta or offset bit-packing for integers, then DEFLATE or `ruzstd`, and a checksum per block. It should land near Parquet in size because the techniques are the same (**estimate, untested**).

- `ruzstd` only [compresses at about level 1](https://github.com/KillingSpark/zstd-rs#compression). A Parquet contributor measured its decoder [about five times slower than C](https://github.com/apache/arrow-rs/issues/12775), at 277-310 MB/s (**sourced**). A month is about 60 MB uncompressed (0.72 GB / 12), so at most about 0.2 s (**estimate**).
- [`pco`](https://github.com/pcodec/pcodec) 1.1.0 is a strong pure-Rust integer codec designed to be embedded in another format. It handles integers up to 64 bits and uses `unsafe` internally. Try it only if simple packing disappoints.
- No other tool can read the result, so export would be required.

### SQLite

- **Decimals:** integers are stored in [0 to 8 bytes](https://www.sqlite.org/fileformat2.html#record_format). There is no exact decimal column type; the decimal extension [works on text and is not in the standard build](https://www.sqlite.org/floatingpoint.html). Store scaled `INTEGER` values and keep the scale in the schema.
- **Fit as a document:** SQLite recommends itself as an [application file format](https://www.sqlite.org/appfileformat.html), because a ZIP must be rewritten for any change.
- **Inside a ZIP it loses its advantages.** It must be unpacked to a temporary file, or loaded whole through [`serialize`](https://github.com/rusqlite/rusqlite#optional-features).
- **"Save" changes meaning.** Edits commit in place. An explicit Save needs a working copy, for example with [`VACUUM INTO`](https://www.sqlite.org/lang_vacuum.html), which rewrites everything again. Copying a live file without its journal [can corrupt it](https://www.sqlite.org/howtocorrupt.html), a real risk with synced folders.
- **Hostile input:** SQLite treats any malfunction from a bad file as a [serious bug](https://www.sqlite.org/security.html) and documents hardening settings. Flaws still occur in C: [RUSTSEC-2026-0459](https://rustsec.org/advisories/RUSTSEC-2026-0459.html) exposed uninitialised memory from a crafted database and log pair (fixed in the version above).

### Not worth measuring now

- **redb:** pure Rust, transactional, with a [stable format](https://github.com/cberner/redb#status). It is a key-value store and [declined built-in compression](https://github.com/cberner/redb/issues/301). A plain open of an altered file [may panic](https://github.com/cberner/redb/blob/v5.0.1/src/db.rs#L2436-L2454); the full check reads the whole file. Column blocks stored as redb values are the pure-Rust fallback if ZIP saves prove too slow and SQLite is refused.
- **DuckDB:** technically strong, with [38-digit decimals](https://duckdb.org/docs/2.0/sql/data_types/numeric.html), but it brings a full C++ engine. Default features of its [build crate](https://crates.io/crates/libduckdb-sys) download a prebuilt library. Files in the new 2.0 format [cannot be read by older versions](https://duckdb.org/docs/2.0/internals/storage.html).
- **Vortex:** the format has been declared [stable since 0.36](https://github.com/vortex-data/vortex/blob/0.99.0/README.md), but the library API still changes. It pulls in more than 30 of its own crates, and a text count found over 1,000 `unsafe` sites in `vortex-array` alone. Reconsider after 1.0.
- **Lance:** a dataset is a [directory tree](https://github.com/lance-format/lance/blob/main/docs/src/format/table/layout.md), and the crate requires DataFusion and Tokio.
- **Arrow IPC:** good for exchange or a cache. It has [optional LZ4 or Zstandard buffers](https://arrow.apache.org/docs/format/Columnar.html), but none of Parquet's compact encodings.
- **Polars** is a query engine over these formats, not a storage format. **Turso** is a Rust rewrite of SQLite, [not yet 1.0](https://github.com/tursodatabase/turso#is-turso-database-ready-for-production-use).

### ZIP, directory or SQLite file?

- **ZIP:** the default. It is one portable file, saved by a single rename.
- **Directory:** reject it as the user's document. It makes saves cheap, but a partial copy or sync breaks it, and it is not one file. It remains a possible private cache.
- **SQLite file:** deserves consideration only if measured ZIP saves are unacceptable. Choosing it means accepting C and changing the save model.

## What the measurement must settle

Use synthetic data: one month, one year and five years, with realistic text and code cardinality.

1. Bytes per line for Parquet (LZ4_RAW and GZIP), the own encoding and SQLite.
2. Time and peak memory to import one month.
3. Time to scan the amount and driver columns for a month and a year.
4. Time to fetch 1, 100 and 10,000 source lines by id from a cold open.
5. Save time and peak memory after a one-field edit with five years stored, on an SSD and a slow or synced folder. **This decides the container.**
6. Behaviour on truncated, bit-flipped and oversized-count files: error, panic or large allocation.
7. Added build time, binary size and dependency count.
8. Size and save cost if calculated results are stored as separate, disposable parts, using the same encoding.

A reasonable rule: choose Parquet unless the own encoding is close in size and speed and clearly safer on test 6. Consider SQLite only if test 5 fails.

## Not confirmed

- All sizes for CostCraft data. The estimates borrow TPC-H's shape.
- LZ4_RAW and GZIP sizes. The published figures cover Snappy and Zstandard only.
- Any speed for the own encoding, or for Parquet read through a stored ZIP entry.
- Whether amounts fit 18 digits. If not, `INT64` is ruled out and 128-bit values are needed.
- redb and `duckdb-rs` on WebAssembly, and Vortex reads from inside a ZIP.
- The licences of the full dependency trees. Only the named crates were checked.
- `unsafe` levels come from a text search, not an audit.
