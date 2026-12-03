//! One column's Arrow IPC file.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow::array::{Array as _, ArrayRef, Float64Array, LargeStringArray, RecordBatch, make_array};
use arrow::buffer::Buffer;
use arrow::datatypes::{DataType, Field, Schema};
use arrow::ipc::convert::try_fb_to_schema;
use arrow::ipc::reader::{FileDecoder, read_footer_length};
use arrow::ipc::root_as_footer;
use arrow::ipc::writer::FileWriter;
use serde::{Deserialize, Serialize};

use crate::{Table, TableError, TableResult};

/// A column written for code to read: little-endian `f64` (NaN: missing), or UTF-8 text with `i64`
/// offsets (rows + 1), in an Arrow IPC file. `values` and `offsets` say where they are in it, in
/// bytes (start, length), so a program without an Arrow library maps them too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnFile {
    /// The file.
    pub file: PathBuf,
    /// The numbers, or the text.
    pub values: (u64, u64),
    /// Where each text starts; none for numbers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offsets: Option<(u64, u64)>,
}

pub(super) fn io(path: &Path) -> impl Fn(std::io::Error) -> TableError + '_ {
    move |e| TableError::Io(path.display().to_string(), e)
}

/// The file's bytes, mapped read-only.
pub(super) fn map(path: &Path) -> TableResult<Buffer> {
    let file = File::open(path).map_err(io(path))?;
    if file.metadata().map_err(io(path))?.len() == 0 {
        return Ok(Buffer::from_vec(Vec::<u8>::new()));
    }
    // SAFETY: column files are written whole, renamed into place and never written again; the
    // person's own files are never mapped
    let map = unsafe { memmap2::Mmap::map(&file) }.map_err(io(path))?;
    Ok(Buffer::from(bytes::Bytes::from_owner(map)))
}

/// The batches of the Arrow file mapped as `data`, without a copy.
fn batches(data: &Buffer) -> TableResult<(Arc<Schema>, Vec<RecordBatch>)> {
    let bad = |m: &str| TableError::Arrow(arrow::error::ArrowError::ParseError(m.into()));
    let n = data.len();
    if n < 10 {
        return Err(bad("not an Arrow file"));
    }
    let tail: [u8; 10] = data[n - 10..].try_into().map_err(|_| bad("not an Arrow file"))?;
    let len = read_footer_length(tail)?;
    let start = n.checked_sub(10 + len).ok_or_else(|| bad("not a whole Arrow file"))?;
    let footer = root_as_footer(&data[start..n - 10]).map_err(|e| bad(&e.to_string()))?;
    let schema =
        Arc::new(try_fb_to_schema(footer.schema().ok_or_else(|| bad("no schema"))?).map_err(|e| bad(&e.to_string()))?);
    let mut decoder = FileDecoder::new(schema.clone(), footer.version());
    let slice = |b: &arrow::ipc::Block| {
        let (at, len) = (b.offset() as usize, b.bodyLength() as usize + b.metaDataLength() as usize);
        if at.checked_add(len).is_none_or(|end| end > n) {
            Err(bad("a block past the file's end"))
        } else {
            Ok(data.slice_with_length(at, len))
        }
    };
    for b in footer.dictionaries().iter().flatten() {
        decoder.read_dictionary(b, &slice(b)?)?;
    }
    let mut out = Vec::new();
    for b in footer.recordBatches().iter().flatten() {
        out.extend(decoder.read_record_batch(b, &slice(b)?)?);
    }
    Ok((schema, out))
}

/// Writes `array` as the one column of an Arrow file at `path`: whole or not at all, and
/// read-only once written.
pub fn write_column(path: &Path, field: &Field, array: &ArrayRef) -> TableResult<()> {
    // The column's role, unit and label are in the field's metadata
    let field = Field::new(field.name(), array.data_type().clone(), true).with_metadata(field.metadata().clone());
    let schema = Arc::new(Schema::new(vec![field]));
    let batch = RecordBatch::try_new(schema.clone(), vec![array.clone()])?;
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = path.with_extension(format!("part-{}-{n}", std::process::id()));
    let written = (|| {
        let mut w = FileWriter::try_new(File::create(&part).map_err(io(&part))?, &schema)?;
        w.write(&batch)?;
        w.finish()?;
        drop(w);
        let mut p = std::fs::metadata(&part).map_err(io(&part))?.permissions();
        p.set_readonly(true);
        std::fs::set_permissions(&part, p).map_err(io(&part))?;
        std::fs::rename(&part, path).map_err(io(path))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// The column in the file `write_column` wrote, mapped.
pub fn map_column(path: &Path) -> TableResult<ArrayRef> {
    Ok(mapped(path)?.1)
}

fn mapped(path: &Path) -> TableResult<(Field, ArrayRef, Buffer)> {
    let data = map(path)?;
    let (schema, batches) = batches(&data)?;
    let [batch] = batches.as_slice() else {
        return Err(TableError::Length(format!("{}: {} batches, not one", path.display(), batches.len())));
    };
    if batch.num_columns() != 1 {
        return Err(TableError::Length(format!("{}: {} columns, not one", path.display(), batch.num_columns())));
    }
    Ok((schema.field(0).clone(), batch.column(0).clone(), data))
}

impl ColumnFile {
    /// The column file at `path`; an error when code cannot read it as it is (another type, missing
    /// values, compressed).
    pub fn of(path: &Path) -> TableResult<Self> {
        let (_, array, data) = mapped(path)?;
        // Where each buffer is in the file
        let place = |b: &Buffer, len: usize| -> TableResult<(u64, u64)> {
            let at = (b.as_ptr() as usize).wrapping_sub(data.as_ptr() as usize);
            match len == 0 || at.checked_add(len).is_some_and(|end| end <= data.len()) {
                true => Ok((if len == 0 { 0 } else { at as u64 }, len as u64)),
                false => Err(TableError::Length(format!("{}: compressed or unaligned", path.display()))),
            }
        };
        if array.null_count() > 0 {
            return Err(TableError::Length(format!("{}: missing values", path.display())));
        }
        let d = array.to_data();
        let rows = array.len();
        let file = path.canonicalize().map_err(io(path))?;
        match array.data_type() {
            DataType::Float64 => Ok(ColumnFile { file, values: place(&d.buffers()[0], rows * 8)?, offsets: None }),
            DataType::LargeUtf8 => {
                let text = d.buffer::<i64>(0).last().copied().unwrap_or(0) as usize;
                Ok(ColumnFile {
                    file,
                    values: place(&d.buffers()[1], text)?,
                    offsets: Some(place(&d.buffers()[0], (rows + 1) * 8)?),
                })
            }
            other => Err(TableError::Length(format!("{}: a column of {other}", path.display()))),
        }
    }
}

impl Table {
    /// Column `column` written for code to read, into `path` when it is not there yet.
    pub fn column_file(&self, column: &str, path: &Path) -> TableResult<ColumnFile> {
        if !path.is_file() {
            let array: ArrayRef = if self.is_numeric(column) {
                let v: Vec<f64> = self.values(column)?.into_iter().map(|x| x.unwrap_or(f64::NAN)).collect();
                Arc::new(Float64Array::from(v))
            } else {
                Arc::new(LargeStringArray::from(self.labels(column)?))
            };
            write_column(path, &Field::new(column, array.data_type().clone(), true), &array)?;
        }
        ColumnFile::of(path)
    }

    /// A table of the column files `(name, path)`, mapped.
    pub fn of_column_files(columns: &[(String, PathBuf)]) -> TableResult<Table> {
        let (mut fields, mut arrays) = (Vec::new(), Vec::new());
        for (name, path) in columns {
            let (field, array, _) = mapped(path)?;
            fields.push(field.with_name(name));
            arrays.push(array);
        }
        if arrays.is_empty() {
            return Table::from_arrays(Vec::new());
        }
        Ok(Table::new(RecordBatch::try_new(Arc::new(Schema::new(fields)), arrays)?))
    }
}

/// An array over `buffers` as they are.
pub(super) fn array(ty: DataType, rows: usize, nulls: Option<Buffer>, buffers: Vec<Buffer>) -> TableResult<ArrayRef> {
    let data = arrow::array::ArrayData::builder(ty).len(rows).null_bit_buffer(nulls).buffers(buffers).build()?;
    Ok(make_array(data))
}
