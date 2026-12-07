# kitchen-table

One table for the neuro-kitchen apps (lucem, garnish, dsp-kitchen), on
[Arrow](https://arrow.apache.org/) arrays, on native targets and in the browser
(`wasm32-unknown-unknown`).

- **`Table`**: Arrow arrays (a `RecordBatch`) and each column's role (a measurement, a grouping,
  an identifier), unit and label for axes and legends. Operations and figures read it as plain
  vectors: `values(col) -> Vec<Option<f64>>`, `labels(col) -> Vec<String>`,
  `groups(value, by)` (the measurements of each group, in the order groups first appear).
- **`TableView`**: what a table screen shows: each cell's text and number, the filters people
  type (`> 10`, `10..50`, `= Tumor`, `!= Tumor`, plain text), search, sort; CSV out and in.
- **`order`**: the row order a view asks for (sorted by a column, missing values last, optionally
  only the rows with one value of a text column), as indices into the caller's records.
- **Tables larger than memory** (feature `mapped`, native): each column an Arrow file of its own,
  memory-mapped; opened on its own threads, with progress, cancel and `await`; a size limit on the
  folder they are kept in (`$KITCHEN_CACHE_GB`, 20). A Parquet file opens with nothing converted: a
  column's file is written when first used. The free disk space is checked before converting.
  `open_with` fills column files from any reader, piece by piece. Steps on a mapped table run in
  batches, their result a new mapped table, reused when the same steps run again.
- **Parquet** in and out, from bytes on every target and from files off wasm. A column's role,
  unit and label travel in the file (Arrow field metadata `kitchen.role`, `kitchen.unit`,
  `kitchen.label`).

## Two engines, one API

| Engine | Where | What |
|---|---|---|
| Arrow compute kernels | always (the browser's engine) | sort, filter, take, casts, summaries, and everything above |
| Polars 0.55 (feature `polars`, off by default) | native only | lazy queries (`query`), `group_by`, `join` |

Polars keeps its own Arrow (`polars-arrow`), so the table crosses to Polars and back through the
Arrow C Data Interface: numbers, booleans and dates cross without a copy (the same buffers on both
sides); text becomes Polars' string views over the same bytes (one 16-byte view per row is
built). Polars does not build for wasm32 (`polars-core` → `polars-async` → tokio → mio), so the
dependency exists only off wasm and the feature does nothing there.

### Steps and engines

`Step` is a table change written as data (filter, sort, derive, group by and the rest), so a session
or a pipeline can keep it. `Engine` runs steps: `ArrowEngine` everywhere, `PolarsEngine` with the
feature `polars`. `Table::apply` uses `default_engine()`. Every step gives a new table; its input is
left as it was. The test `engines_agree` holds the engines to the same answers.

### Summaries

`Table::summary` (or `summary_of` for some columns) gives each column's shape for a table header:
counts, missing, range, a histogram or the commonest labels (`SummarySpec` sets the bins).

## Parquet codecs

| Target | Codecs |
|---|---|
| native | none, Snappy (the default), gzip, LZ4, Brotli, zstd |
| `wasm32-unknown-unknown` | none, Snappy, gzip (zlib-rs), LZ4, Brotli: the pure-Rust ones |

zstd is C (zstd-sys) and is left out of the browser build: a zstd file (Polars' default) reads
natively only. Snappy is the default so what kitchen-table writes reads everywhere.

## Use

```rust
use kitchen_table::{ColumnData, ColumnMeta, Role, Table, TableView};

let units = Table::from_columns(vec![
    ("unit", ColumnData::U32(vec![0, 1, 2])),
    ("label", ColumnData::Text(vec!["good".into(), "mua".into(), "good".into()])),
    ("rate", ColumnData::F64(vec![4.0, 9.5, 1.25])),
])?
.with_meta("rate", ColumnMeta::role(Role::Measure).unit("Hz"))?;

let good = kitchen_table::Only { column: "label", value: "good" };
assert_eq!(kitchen_table::order(&units, "unit", "rate", true, Some(good))?, [0, 2]);
let view = TableView::of(&units);
assert_eq!(view.order(&[(2, "> 2".into())], "", None), [0, 1]);
let bytes = units.to_parquet(kitchen_table::Compression::default())?;
assert_eq!(Table::from_parquet(bytes)?.axis_label("rate"), "rate (Hz)");
# Ok::<(), kitchen_table::TableError>(())
```

The kitchen-ui table shows one through its `kitchen-table` feature
(`TableData::from_table`).

Licence: MIT OR Apache-2.0.
