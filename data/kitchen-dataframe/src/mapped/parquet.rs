//! A Parquet file opened without reading its columns: each gets its column file when first used.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use arrow::array::ArrayRef;
use arrow::compute::{cast, concat};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use parquet::arrow::ProjectionMask;
use parquet::arrow::arrow_reader::{
    ArrowReaderMetadata, ArrowReaderOptions, ParquetRecordBatchReader, ParquetRecordBatchReaderBuilder,
};

use super::cache::{Cache, SourceState};
use super::column::{io, map_column};
use super::open::{ROWS, changed, state_of};
use super::spool::{Spool, kept_type, need_space, row_bytes};
use super::steps::Store;
use crate::columns::ColumnSource;
use crate::{Table, TableResult};

#[derive(Debug)]
struct Source {
    path: PathBuf,
    state: SourceState,
    folder: PathBuf,
    cache: Cache,
    meta: ArrowReaderMetadata,
    schema: SchemaRef,
    /// A lock per column: asked twice at once, it is made once.
    making: Vec<Mutex<()>>,
}

pub(super) fn open(path: &Path, cache: &Cache) -> TableResult<Table> {
    let state = state_of(path)?;
    let file = File::open(path).map_err(io(path))?;
    let meta = ArrowReaderMetadata::load(&file, ArrowReaderOptions::new())?;
    let fields: Vec<Field> = meta
        .schema()
        .fields()
        .iter()
        .map(|f| f.as_ref().clone().with_data_type(kept_type(f.data_type())).with_nullable(true))
        .collect();
    let schema = Arc::new(Schema::new(fields));
    let rows = meta.metadata().file_metadata().num_rows().max(0) as usize;
    let folder = cache.folder_of(path, state);
    let making = schema.fields().iter().map(|_| Mutex::new(())).collect();
    let store = Store::new(cache, &folder);
    let source =
        Source { path: path.to_path_buf(), state, folder, cache: cache.clone(), meta, schema: schema.clone(), making };
    let mut t = Table::of_source(schema, rows, Arc::new(source));
    t.store = Some(Arc::new(store));
    Ok(t)
}

impl Source {
    fn kept(&self, index: usize) -> &DataType {
        self.schema.field(index).data_type()
    }

    /// The column's batches, of these rows only when asked.
    fn batches(&self, index: usize, part: Option<(usize, usize)>) -> TableResult<ParquetRecordBatchReader> {
        if SourceState::of(&self.path) != Some(self.state) {
            return Err(changed(&self.path));
        }
        let file = File::open(&self.path).map_err(io(&self.path))?;
        let b = ParquetRecordBatchReaderBuilder::new_with_metadata(file, self.meta.clone());
        let only = ProjectionMask::roots(b.parquet_schema(), [index]);
        let b = b.with_projection(only).with_batch_size(ROWS);
        Ok(match part {
            Some((offset, len)) => b.with_offset(offset).with_limit(len),
            None => b,
        }
        .build()?)
    }

    /// The bytes making the column's file takes: its values, twice for a moment.
    fn space(&self, index: usize) -> u64 {
        let m = self.meta.metadata();
        let rows = m.file_metadata().num_rows().max(0) as u64;
        let fixed = rows * row_bytes(self.kept(index));
        let text = match self.kept(index) {
            DataType::LargeUtf8 => {
                // Repeated text may be stored once in the file: this is a lower bound then
                let leaves: Vec<usize> = (0..m.file_metadata().schema_descr().num_columns())
                    .filter(|c| m.file_metadata().schema_descr().get_column_root_idx(*c) == index)
                    .collect();
                m.row_groups()
                    .iter()
                    .flat_map(|g| leaves.iter().map(|c| g.column(*c).uncompressed_size().max(0) as u64))
                    .sum()
            }
            _ => 0,
        };
        2 * (fixed + text)
    }
}

impl ColumnSource for Source {
    fn column(&self, index: usize) -> TableResult<ArrayRef> {
        let _one = self.making[index].lock().unwrap_or_else(|e| e.into_inner());
        let file = self.folder.join(format!("{index}.arrow"));
        if !file.is_file() {
            std::fs::create_dir_all(&self.folder).map_err(io(&self.folder))?;
            need_space(&self.folder, self.space(index))?;
            // A folder of its own: another window may make the same column
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let part = self.folder.join(format!("{index}.part-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&part).map_err(io(&part))?;
            let made = (|| {
                let mut spool = Spool::new(&part, index, self.schema.field(index))?;
                for b in self.batches(index, None)? {
                    spool.push(b?.column(0))?;
                }
                spool.finish(&part)?;
                if SourceState::of(&self.path) != Some(self.state) {
                    return Err(changed(&self.path));
                }
                std::fs::rename(part.join(format!("{index}.arrow")), &file).map_err(io(&file))
            })();
            let _ = std::fs::remove_dir_all(&part);
            made?;
        }
        let a = map_column(&file)?;
        self.cache.touch(&self.folder);
        self.cache.prune(std::slice::from_ref(&self.folder));
        Ok(a)
    }

    fn rows(&self, index: usize, offset: usize, len: usize) -> TableResult<ArrayRef> {
        let file = self.folder.join(format!("{index}.arrow"));
        if file.is_file() {
            return Ok(map_column(&file)?.slice(offset, len));
        }
        let ty = self.kept(index);
        let parts: Vec<ArrayRef> = self
            .batches(index, Some((offset, len)))?
            .map(|b| Ok(cast(b?.column(0), ty)?))
            .collect::<TableResult<_>>()?;
        match parts.is_empty() {
            true => Ok(arrow::array::new_empty_array(ty)),
            false => Ok(concat(&parts.iter().map(|a| a.as_ref()).collect::<Vec<_>>())?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::open::tests::dir;
    use super::super::{Progress, open_now};
    use super::*;
    use crate::ColumnData;

    #[test]
    fn a_column_is_converted_when_first_used() {
        let d = dir("lazy");
        let path = d.join("t.parquet");
        let n = 200_000;
        let t = Table::from_columns(vec![
            ("x", ColumnData::F64((0..n).map(f64::from).collect())),
            ("s", ColumnData::Text((0..n).map(|i| format!("r{i}")).collect())),
            ("b", ColumnData::Bool((0..n).map(|i| i % 3 == 0).collect())),
        ])
        .unwrap();
        crate::parquet::write_parquet_file(&t, &path, crate::Compression::default()).unwrap();
        let cache = Cache::new(d.join("cache"));
        let files = || {
            std::fs::read_dir(&cache.dir)
                .into_iter()
                .flatten()
                .flatten()
                .flat_map(|f| std::fs::read_dir(f.path()).unwrap().flatten())
                .filter(|e| e.path().extension().is_some_and(|x| x == "arrow"))
                .count()
        };
        let m = open_now(&path, &cache, &Progress::default()).unwrap();
        assert_eq!((m.height(), m.names()), (n as usize, t.names()));
        assert!(m.is_numeric("x") && !m.is_numeric("s"));
        // A preview reads its rows only
        let part = m.slice(100_000, 3).slice(1, 2);
        assert_eq!(part.labels("s").unwrap(), ["r100001", "r100002"]);
        assert_eq!(files(), 0);
        assert_eq!(m.values("x").unwrap()[123_456], Some(123_456.0));
        assert_eq!(files(), 1);
        assert!(m.is_loaded("x") && !m.is_loaded("s"));
        assert_eq!(m.labels("s").unwrap(), t.labels("s").unwrap());
        assert_eq!(m.values("b").unwrap(), t.values("b").unwrap());
        // Changed meanwhile: what was read stays, the rest is refused
        let m = open_now(&path, &Cache::new(d.join("other")), &Progress::default()).unwrap();
        m.values("x").unwrap();
        std::fs::write(&path, b"").unwrap();
        assert_eq!(m.values("x").unwrap().len(), n as usize);
        assert!(m.labels("s").unwrap_err().to_string().contains("changed"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
