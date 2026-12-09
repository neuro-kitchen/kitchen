//! Parquet in and out (the `parquet` crate), from and to bytes on every target and files off
//! wasm. A column's role, unit and label travel in the Arrow schema Parquet keeps.
//!
//! Codecs: off wasm every codec Parquet names here (Snappy, gzip, LZ4, Brotli, zstd); on
//! `wasm32` the pure-Rust ones only (Snappy, gzip through zlib-rs, LZ4, Brotli): zstd is C
//! (zstd-sys), so a zstd file (Polars' default) does not read in a browser build.

use std::io::Write;

use arrow::compute::concat_batches;
use arrow::record_batch::RecordBatchReader as _;
use bytes::Bytes;
use parquet::arrow::ArrowWriter;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::basic::{BrotliLevel, GzipLevel};
use parquet::file::properties::WriterProperties;

use crate::{Table, TableResult};

/// How a Parquet file's pages are compressed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Compression {
    /// Not compressed.
    None,
    /// Snappy: fast, read on every target (the default).
    #[default]
    Snappy,
    /// gzip.
    Gzip,
    /// LZ4 (raw).
    Lz4,
    /// Brotli: small, slow to write.
    Brotli,
    /// zstd: small and fast, off wasm only.
    #[cfg(not(target_arch = "wasm32"))]
    Zstd,
}

impl Compression {
    /// Every codec this build writes and reads.
    pub fn available() -> &'static [Compression] {
        &[
            Compression::None,
            Compression::Snappy,
            Compression::Gzip,
            Compression::Lz4,
            Compression::Brotli,
            #[cfg(not(target_arch = "wasm32"))]
            Compression::Zstd,
        ]
    }

    fn parquet(self) -> parquet::basic::Compression {
        use parquet::basic::Compression as P;
        match self {
            Compression::None => P::UNCOMPRESSED,
            Compression::Snappy => P::SNAPPY,
            Compression::Gzip => P::GZIP(GzipLevel::default()),
            Compression::Lz4 => P::LZ4_RAW,
            Compression::Brotli => P::BROTLI(BrotliLevel::default()),
            #[cfg(not(target_arch = "wasm32"))]
            Compression::Zstd => P::ZSTD(parquet::basic::ZstdLevel::default()),
        }
    }
}

/// Writes `table` as Parquet to `out`.
pub fn write_parquet<W: Write + Send>(table: &Table, out: W, compression: Compression) -> TableResult<()> {
    let batch = table.to_batch()?;
    let props = WriterProperties::builder().set_compression(compression.parquet()).build();
    let mut writer = ArrowWriter::try_new(out, batch.schema(), Some(props))?;
    writer.write(&batch)?;
    writer.close()?;
    Ok(())
}

/// `table` as Parquet bytes.
pub fn to_parquet(table: &Table, compression: Compression) -> TableResult<Vec<u8>> {
    let mut out = Vec::new();
    write_parquet(table, &mut out, compression)?;
    Ok(out)
}

fn read<R: parquet::file::reader::ChunkReader + 'static>(input: R) -> TableResult<Table> {
    let reader = ParquetRecordBatchReaderBuilder::try_new(input)?.build()?;
    let schema = reader.schema();
    let batches = reader.collect::<Result<Vec<_>, _>>()?;
    Ok(Table::new(concat_batches(&schema, &batches)?))
}

/// The table in Parquet `bytes`.
pub fn from_parquet(bytes: impl Into<Bytes>) -> TableResult<Table> {
    read(bytes.into())
}

/// Writes `table` as a Parquet file at `path` (replacing it). Returns the bytes written.
#[cfg(not(target_arch = "wasm32"))]
pub fn write_parquet_file(table: &Table, path: &std::path::Path, compression: Compression) -> TableResult<u64> {
    let io = |e| crate::TableError::Io(path.display().to_string(), e);
    let file = std::fs::File::create(path).map_err(io)?;
    write_parquet(table, &file, compression)?;
    Ok(file.metadata().map_err(io)?.len())
}

/// Reads the Parquet file at `path`.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_parquet_file(path: &std::path::Path) -> TableResult<Table> {
    let file = std::fs::File::open(path).map_err(|e| crate::TableError::Io(path.display().to_string(), e))?;
    read(file)
}

impl Table {
    /// The table as Parquet bytes ([`to_parquet`]).
    pub fn to_parquet(&self, compression: Compression) -> TableResult<Vec<u8>> {
        to_parquet(self, compression)
    }

    /// The table in Parquet bytes ([`from_parquet`]).
    pub fn from_parquet(bytes: impl Into<Bytes>) -> TableResult<Table> {
        from_parquet(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColumnData, ColumnMeta, Role, TableError};

    fn units() -> Table {
        Table::from_columns(vec![
            ("index", ColumnData::U32(vec![0, 1, 2, 3])),
            ("label", ColumnData::Text(["good", "mua", "good", "noise"].map(String::from).to_vec())),
            ("rate", ColumnData::OptF64(vec![Some(4.0), Some(9.5), None, Some(1.25)])),
        ])
        .unwrap()
        .with_meta("rate", ColumnMeta::role(Role::Measure).unit("Hz"))
        .unwrap()
    }

    #[test]
    fn parquet_round_trips_with_every_codec_and_keeps_the_meta() {
        let t = units();
        for &c in Compression::available() {
            let bytes = t.to_parquet(c).unwrap();
            assert!(!bytes.is_empty());
            let back = Table::from_parquet(bytes).unwrap();
            assert_eq!(back, t, "{c:?}");
            assert_eq!(back.axis_label("rate"), "rate (Hz)", "{c:?}");
        }
        assert!(Table::from_parquet(b"not parquet".to_vec()).is_err());
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn parquet_files() {
        let dir = std::env::temp_dir().join(format!("kitchen-table-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("units.parquet");
        let t = units();
        assert!(write_parquet_file(&t, &path, Compression::default()).unwrap() > 0);
        assert_eq!(read_parquet_file(&path).unwrap(), t);
        assert!(matches!(read_parquet_file(&dir.join("absent.parquet")), Err(TableError::Io(..))));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
