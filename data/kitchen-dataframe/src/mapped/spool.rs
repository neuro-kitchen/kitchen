//! A column written as its values come.

use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};

use arrow::array::{Array as _, ArrayRef, BooleanBufferBuilder, cast::AsArray as _};
use arrow::compute::cast;
use arrow::datatypes::{DataType, Field};

use super::cache::line_of;
use super::column::{array, io, map, write_column};
use super::task::Progress;
use crate::{TableError, TableResult};

/// How a column of `ty` is kept: a number, date or yes/no as it is, the rest as text.
pub(super) fn kept_type(ty: &DataType) -> DataType {
    match ty {
        DataType::Boolean => DataType::Boolean,
        t if (t.is_numeric() || t.is_temporal()) && t.primitive_width().is_some() => t.clone(),
        _ => DataType::LargeUtf8,
    }
}

/// The bytes a row of `ty` takes, text's own bytes aside.
pub(super) fn row_bytes(ty: &DataType) -> u64 {
    kept_type(ty).primitive_width().map_or(8, |w| w as u64)
}

/// The columns of a table being written ([`super::open_with`]), in the order they are added.
pub struct Columns<'a> {
    dir: &'a Path,
    /// Cancels the work.
    pub progress: &'a Progress,
    names: Vec<String>,
}

/// One column of [`Columns`]: pushed part by part, then finished.
pub struct ColumnWriter {
    spool: Spool,
    dir: PathBuf,
    progress: Progress,
}

impl<'a> Columns<'a> {
    pub(super) fn new(dir: &'a Path, progress: &'a Progress) -> Self {
        Self { dir, progress, names: Vec::new() }
    }

    /// Adds a column.
    pub fn add(&mut self, field: &Field) -> TableResult<ColumnWriter> {
        let spool = Spool::new(self.dir, self.names.len(), field)?;
        self.names.push(field.name().clone());
        Ok(ColumnWriter { spool, dir: self.dir.to_path_buf(), progress: self.progress.clone() })
    }

    /// Refuses when the disk has less than `bytes` free.
    pub fn need(&self, bytes: u64) -> TableResult<()> {
        need_space(self.dir, bytes)
    }

    pub(super) fn list(self) -> TableResult<()> {
        let list = self.dir.join("columns.txt");
        let names: String = self.names.iter().map(|n| line_of(n) + "\n").collect();
        std::fs::write(&list, names).map_err(io(&list))
    }
}

impl ColumnWriter {
    /// Adds `part`'s values.
    pub fn push(&mut self, part: &ArrayRef) -> TableResult<()> {
        self.progress.check()?;
        self.spool.push(part)
    }

    /// Writes the column's file.
    pub fn finish(self) -> TableResult<()> {
        self.spool.finish(&self.dir)
    }
}

/// Refuses when the disk of `dir` has less than `bytes` free.
pub(super) fn need_space(dir: &Path, bytes: u64) -> TableResult<()> {
    // A disk that does not say is tried
    fs4::available_space(dir).map_or(Ok(()), |free| enough(dir, free, bytes))
}

fn enough(dir: &Path, free: u64, bytes: u64) -> TableResult<()> {
    let gb = |b: u64| b as f64 / 1e9;
    match free >= bytes {
        true => Ok(()),
        false => Err(TableError::Length(format!(
            "not enough disk space in {}: about {:.2} GB is needed, {:.2} GB is free",
            dir.display(),
            gb(bytes),
            gb(free)
        ))),
    }
}

/// A column's values as they come, in files of their own.
pub(super) struct Spool {
    index: usize,
    field: Field,
    /// As kept: a number as it is, yes or no, else text.
    ty: DataType,
    values: BufWriter<File>,
    /// Where each text starts.
    offsets: Option<BufWriter<File>>,
    at: i64,
    bits: BooleanBufferBuilder,
    nulls: BooleanBufferBuilder,
    missing: usize,
    rows: usize,
    paths: [PathBuf; 2],
}

impl Spool {
    pub(super) fn new(dir: &Path, index: usize, field: &Field) -> TableResult<Self> {
        let ty = kept_type(field.data_type());
        let paths = [dir.join(format!("{index}.values")), dir.join(format!("{index}.offsets"))];
        let create = |p: &PathBuf| -> TableResult<BufWriter<File>> {
            Ok(BufWriter::with_capacity(1 << 18, File::create(p).map_err(io(p))?))
        };
        let mut offsets = (ty == DataType::LargeUtf8).then(|| create(&paths[1])).transpose()?;
        if let Some(o) = &mut offsets {
            o.write_all(&0i64.to_le_bytes()).map_err(io(&paths[1]))?;
        }
        Ok(Self {
            index,
            field: field.clone(),
            values: create(&paths[0])?,
            offsets,
            at: 0,
            bits: BooleanBufferBuilder::new(0),
            nulls: BooleanBufferBuilder::new(0),
            missing: 0,
            rows: 0,
            ty,
            paths,
        })
    }

    pub(super) fn push(&mut self, column: &ArrayRef) -> TableResult<()> {
        let column = if *column.data_type() == self.ty { column.clone() } else { cast(column, &self.ty)? };
        let rows = column.len();
        match column.nulls() {
            Some(n) => self.nulls.append_buffer(n.inner()),
            None => self.nulls.append_n(rows, true),
        }
        self.missing += column.null_count();
        self.rows += rows;
        let d = column.to_data();
        if self.ty == DataType::Boolean {
            self.bits.append_buffer(column.as_boolean().values());
        } else if let Some(offsets) = &mut self.offsets {
            let s = column.as_string::<i64>();
            let o = s.value_offsets();
            let (from, to) = (o[0], o[rows]);
            self.values.write_all(&s.value_data()[from as usize..to as usize]).map_err(io(&self.paths[0]))?;
            for v in &o[1..] {
                offsets.write_all(&(self.at + v - from).to_le_bytes()).map_err(io(&self.paths[1]))?;
            }
            self.at += to - from;
        } else {
            let w = self.ty.primitive_width().unwrap_or(1);
            let bytes = &d.buffers()[0].as_slice()[d.offset() * w..(d.offset() + rows) * w];
            self.values.write_all(bytes).map_err(io(&self.paths[0]))?;
        }
        Ok(())
    }

    /// Writes the column's Arrow file; removes its spools.
    pub(super) fn finish(mut self, dir: &Path) -> TableResult<()> {
        self.values.flush().map_err(io(&self.paths[0]))?;
        drop(self.values);
        if let Some(mut o) = self.offsets.take() {
            o.flush().map_err(io(&self.paths[1]))?;
        }
        let nulls = (self.missing > 0).then(|| self.nulls.finish().into_inner());
        let buffers = match self.ty {
            DataType::Boolean => vec![self.bits.finish().into_inner()],
            DataType::LargeUtf8 => vec![map(&self.paths[1])?, map(&self.paths[0])?],
            _ => vec![map(&self.paths[0])?],
        };
        // An empty map is not aligned for its type
        let a = if self.rows == 0 {
            arrow::array::new_empty_array(&self.ty)
        } else {
            array(self.ty.clone(), self.rows, nulls, buffers)?
        };
        write_column(&dir.join(format!("{}.arrow", self.index)), &self.field, &a)?;
        drop(a);
        for p in &self.paths {
            let _ = std::fs::remove_file(p);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_too_small_disk_is_refused_with_the_space_needed() {
        let why = enough(Path::new("x"), 1_000_000_000, 3_500_000_000).unwrap_err().to_string();
        assert!(why.contains("3.50 GB is needed, 1.00 GB is free"), "{why}");
        assert!(enough(Path::new("x"), 2, 2).is_ok());
        assert!(need_space(&std::env::temp_dir(), u64::MAX).is_err());
    }
}
