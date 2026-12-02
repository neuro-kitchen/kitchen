//! A file opened through column files.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use arrow::array::RecordBatch;
use arrow::csv::ReaderBuilder;
use arrow::csv::reader::Format;
use arrow::datatypes::{DataType, Field, Schema, SchemaRef};

use super::cache::{Cache, SourceState};
use super::column::io;
use super::spool::{ColumnWriter, Columns};
use super::steps::Store;
use super::task::{Progress, Task};
use crate::{Table, TableError, TableResult};

/// Rows read at a time.
pub(super) const ROWS: usize = 65_536;

/// Opens the CSV, TSV, Parquet or Arrow file at `path` on its own thread, its columns mapped from
/// `cache`. `path` is only read. A file opened before, and not changed since, opens at once.
pub fn open(path: &Path, cache: &Cache) -> Task<Table> {
    let (path, cache) = (path.to_path_buf(), cache.clone());
    Task::start(move |p| open_now(&path, &cache, p))
}

/// As [`open`], on this thread. A Parquet file's columns are read when first used.
pub fn open_now(path: &Path, cache: &Cache, progress: &Progress) -> TableResult<Table> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    if matches!(ext.as_str(), "parquet" | "pq") {
        progress.check()?;
        return super::parquet::open(path, cache);
    }
    open_with(path, cache, progress, |columns| fill(path, &ext, columns))
}

/// Opens `path` through column files, for a format read elsewhere: `read` adds the columns. It is
/// called only when they are not there yet for the file as it is now.
pub fn open_with(
    path: &Path,
    cache: &Cache,
    progress: &Progress,
    read: impl FnOnce(&mut Columns) -> TableResult<()>,
) -> TableResult<Table> {
    let state = state_of(path)?;
    let folder = cache.folder_of(path, state);
    cache.make(&folder, progress, |part| {
        progress.total(state.size);
        let mut columns = Columns::new(part, progress);
        read(&mut columns)?;
        columns.list()?;
        progress.done(state.size);
        match SourceState::of(path) == Some(state) {
            true => Ok(()),
            false => Err(changed(path)),
        }
    })?;
    let mut t = cache.table(&folder)?;
    t.store = Some(Arc::new(Store::new(cache, &folder)));
    Ok(t)
}

pub(super) fn state_of(path: &Path) -> TableResult<SourceState> {
    SourceState::of(path).ok_or_else(|| TableError::Io(path.display().to_string(), std::io::ErrorKind::NotFound.into()))
}

pub(super) fn changed(path: &Path) -> TableError {
    TableError::Length(format!("{} changed since it was opened: open it again", path.display()))
}

/// Reads the file batch by batch into `columns`.
fn fill(path: &Path, ext: &str, columns: &mut Columns) -> TableResult<()> {
    let progress = columns.progress;
    let open = || File::open(path).map_err(io(path));
    let total = progress.get().1;
    let (schema, reader): (SchemaRef, Box<dyn Iterator<Item = TableResult<RecordBatch>> + Send>) = match ext {
        "arrow" | "ipc" | "feather" => {
            // Read, never mapped: the file is the person's, and may be shortened while it is open
            // Its values as they are, and one copy while a column is finished; compressed ones take more
            columns.need(total * 2)?;
            let r = arrow::ipc::reader::FileReader::try_new_buffered(open()?, None)?;
            (r.schema(), Box::new(r.map(|x| x.map_err(TableError::from))))
        }
        "csv" | "tsv" | "tab" | "txt" => {
            let sep = if ext == "csv" { b',' } else { b'\t' };
            let format = Format::default().with_header(true).with_delimiter(sep);
            // The whole file says each column's type: a late text in a column of numbers is kept
            let mut file = BufReader::with_capacity(1 << 20, open()?);
            let mut counted = Counted { inner: &mut file, progress, scale: 0.5, from: 0, read: 0, lines: 0 };
            let (schema, _) = format.infer_schema(&mut counted, None)?;
            columns.need(space(&schema, counted.lines + 1, total))?;
            progress.check()?;
            file.rewind().map_err(io(path))?;
            // Dates stay text, as every other reading of a CSV gives them
            let fields: Vec<Field> = schema
                .fields()
                .iter()
                .map(|f| {
                    if f.data_type().is_temporal() {
                        Field::new(f.name(), DataType::Utf8, true)
                    } else {
                        f.as_ref().clone().with_nullable(true)
                    }
                })
                .collect();
            let schema = Arc::new(Schema::new(fields));
            let counted = Owned { inner: file, progress: progress.clone(), from: total / 2, read: 0 };
            let r = ReaderBuilder::new(schema.clone()).with_format(format).with_batch_size(ROWS).build(counted)?;
            (schema, Box::new(r.map(|x| x.map_err(TableError::from))))
        }
        other => return Err(TableError::Length(format!("{}: a {other} file does not open this way", path.display()))),
    };
    let mut spools = schema.fields().iter().map(|f| columns.add(f)).collect::<TableResult<Vec<_>>>()?;
    // Reading and writing at once: a batch is parsed while the last one is written
    let (send, take) = std::sync::mpsc::sync_channel::<TableResult<RecordBatch>>(2);
    std::thread::scope(|s| {
        s.spawn(move || {
            for b in reader {
                let stop = b.is_err();
                if send.send(b).is_err() || stop {
                    return;
                }
            }
        });
        for b in take {
            progress.check()?;
            let b = b?;
            for (spool, column) in spools.iter_mut().zip(b.columns()) {
                spool.push(column)?;
            }
        }
        Ok::<_, TableError>(())
    })?;
    // Each column's Arrow file, a few at a time: one is in memory while it is written
    let n = std::thread::available_parallelism().map_or(1, |n| n.get()).min(2);
    let next = AtomicUsize::new(0);
    let jobs: Vec<std::sync::Mutex<Option<ColumnWriter>>> =
        spools.into_iter().map(|s| std::sync::Mutex::new(Some(s))).collect();
    let results = std::thread::scope(|s| {
        let workers: Vec<_> = (0..n)
            .map(|_| {
                s.spawn(|| -> TableResult<()> {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs.get(i) else { return Ok(()) };
                        progress.check()?;
                        if let Some(spool) = job.lock().unwrap_or_else(|e| e.into_inner()).take() {
                            spool.finish()?;
                        }
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|w| w.join().unwrap_or_else(|_| Err(TableError::Length("a writer stopped".into()))))
            .collect::<Vec<_>>()
    });
    results.into_iter().collect()
}

/// The most the columns of a text file take while they are made: the values, and two columns twice.
fn space(schema: &Schema, rows: u64, text: u64) -> u64 {
    let of = |t: &DataType| {
        // A date is kept as text
        let words = !t.is_numeric() && *t != DataType::Boolean;
        (rows * super::spool::row_bytes(t), words)
    };
    let all: Vec<(u64, bool)> = schema.fields().iter().map(|f| of(f.data_type())).collect();
    // All of the file's text together is no more than the file
    let text = if all.iter().any(|c| c.1) { text } else { 0 };
    let widest = all.iter().map(|c| c.0).max().unwrap_or(0);
    all.iter().map(|c| c.0).sum::<u64>() + 2 * widest + 2 * text
}

/// A reader that reports what it read, and stops when cancelled.
struct Counted<'a, R> {
    inner: R,
    progress: &'a Progress,
    scale: f64,
    from: u64,
    read: u64,
    /// Line ends seen.
    lines: u64,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.progress.check().map_err(std::io::Error::other)?;
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        self.lines += buf[..n].iter().filter(|b| **b == b'\n').count() as u64;
        self.progress.done(self.from + (self.read as f64 * self.scale) as u64);
        Ok(n)
    }
}

struct Owned {
    inner: BufReader<File>,
    progress: Progress,
    from: u64,
    read: u64,
}

impl Read for Owned {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut c = Counted {
            inner: &mut self.inner,
            progress: &self.progress,
            scale: 0.5,
            from: self.from,
            read: self.read,
            lines: 0,
        };
        let n = c.read(buf)?;
        self.read = c.read;
        Ok(n)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::ColumnData;

    pub(in crate::mapped) fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kitchen-mapped-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_csv_opens_mapped_and_is_not_written() {
        let d = dir("csv");
        let path = d.join("t.csv");
        let mut text = String::from("x,n,name\n");
        for i in 0..100_000 {
            text.push_str(&if i == 4 { ",4,\"a,b\"\n".into() } else { format!("{}.5,{i},r{i}\n", i) });
        }
        std::fs::write(&path, &text).unwrap();
        let cache = Cache::new(d.join("cache"));
        let t = open(&path, &cache).join().unwrap();
        assert_eq!(t.height(), 100_000);
        assert_eq!(t.values("x").unwrap()[4], None);
        assert_eq!(t.values("n").unwrap()[99_999], Some(99_999.0));
        assert_eq!(t.labels("name").unwrap()[4], "a,b");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        // Again, from the cache; changed, read anew
        assert_eq!(open(&path, &cache).join().unwrap(), t);
        std::fs::write(&path, "x,n,name\n1,2,c\n").unwrap();
        assert_eq!(open(&path, &cache).join().unwrap().height(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn parquet_and_arrow_open_mapped() {
        let d = dir("pq");
        let t = Table::from_columns(vec![
            ("x", ColumnData::OptF64(vec![Some(1.0), None])),
            ("b", ColumnData::Bool(vec![true, false])),
            ("s", ColumnData::OptText(vec![Some("é".into()), None])),
        ])
        .unwrap();
        let cache = Cache::new(d.join("cache"));
        let path = d.join("t.parquet");
        crate::parquet::write_parquet_file(&t, &path, crate::Compression::default()).unwrap();
        let back = open(&path, &cache).join().unwrap();
        for c in ["x", "b"] {
            assert_eq!(back.values(c).unwrap(), t.values(c).unwrap());
        }
        assert_eq!(back.labels("s").unwrap(), t.labels("s").unwrap());
        let path = d.join("t.arrow");
        let b = t.to_batch().unwrap();
        let mut w = arrow::ipc::writer::FileWriter::try_new(File::create(&path).unwrap(), &b.schema()).unwrap();
        w.write(&b).unwrap();
        w.finish().unwrap();
        let mapped = open(&path, &cache).join().unwrap();
        // Only our copy is mapped: shortening the file changes nothing
        std::fs::write(&path, b"").unwrap();
        assert_eq!(mapped.values("x").unwrap(), t.values("x").unwrap());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn columns_say_where_their_values_are() {
        let d = dir("col");
        let t = Table::from_columns(vec![
            ("x", ColumnData::OptF64(vec![Some(1.5), None])),
            ("s", ColumnData::Text(vec!["a".into(), "bé".into()])),
        ])
        .unwrap();
        let x = t.column_file("x", &d.join("x.arrow")).unwrap();
        let bytes = std::fs::read(&x.file).unwrap();
        let (at, len) = (x.values.0 as usize, x.values.1 as usize);
        assert_eq!(len, 16);
        assert_eq!(f64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()), 1.5);
        let s = t.column_file("s", &d.join("s.arrow")).unwrap();
        let bytes = std::fs::read(&s.file).unwrap();
        assert_eq!(&bytes[s.values.0 as usize..(s.values.0 + s.values.1) as usize], "abé".as_bytes());
        assert_eq!(s.offsets.unwrap().1, 24);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_cache_keeps_to_its_limit_and_a_cancelled_open_leaves_nothing() {
        let d = dir("cache");
        let cache = Cache { dir: d.join("cache"), limit: 10 };
        for (i, n) in ["old", "new"].iter().enumerate() {
            let f = cache.dir.join(n);
            std::fs::create_dir_all(&f).unwrap();
            std::fs::write(f.join("x"), [0u8; 8]).unwrap();
            std::fs::write(f.join(".used"), i.to_string()).unwrap();
        }
        cache.prune(&[]);
        assert!(!cache.dir.join("old").exists() && cache.dir.join("new").exists());
        let path = d.join("t.csv");
        std::fs::write(&path, "x\n1\n").unwrap();
        let p = Progress::default();
        p.cancel();
        assert!(open_now(&path, &cache, &p).is_err());
        assert!(
            !std::fs::read_dir(&cache.dir).unwrap().flatten().any(|e| e.path().display().to_string().contains(".part"))
        );
        std::fs::remove_dir_all(&d).unwrap();
    }
}
