//! Steps on a table larger than memory: read in batches, the outcome in column files of its own, so
//! neither the table nor the outcome is held. A step done before on the same table is there at once.
//!
//! | Step | In memory |
//! |---|---|
//! | filter, drop missing | a yes or no per row |
//! | mutate, z-score | a batch; the other columns are shared, not copied |
//! | fill with the median, sort | one column at a time |
//! | group by | the groups (median: the columns it names) |

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow::array::{Array as _, ArrayRef, BooleanArray, Float64Array, UInt32Array};
use arrow::compute::{filter, take};
use arrow::datatypes::{DataType, Field};

use super::cache::{Cache, hash};
use super::open::ROWS;
use super::spool::{Columns, row_bytes};
use super::task::Progress;
use crate::engine::arrow::{kept, sorted};
use crate::engine::{default_engine, filled_columns, median};
use crate::{ArithOp, ColumnData, Reduce, Step, Table, TableResult};

/// Where a table's steps keep their outcome: its folder, and the folder's cache.
#[derive(Debug)]
pub struct Store {
    cache: Cache,
    folder: PathBuf,
    /// Cancels the steps.
    pub progress: Progress,
}

impl Store {
    pub(super) fn new(cache: &Cache, folder: &Path) -> Self {
        Self { cache: cache.clone(), folder: folder.to_path_buf(), progress: Progress::default() }
    }

    /// The folder of the outcome of `step`.
    fn after(&self, step: &Step) -> PathBuf {
        let key = format!("{}\n{step:?}\n{}", self.folder.display(), env!("CARGO_PKG_VERSION"));
        self.cache.dir.join(format!("step-{:016x}", hash(&key)))
    }
}

/// The batches of rows of a table of `rows`.
fn parts(rows: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..rows.div_ceil(ROWS)).map(move |i| (i * ROWS, ROWS.min(rows - i * ROWS)))
}

/// `t` after `step` (checked before), through `store`.
pub(crate) fn apply(t: &Table, store: &Store, step: &Step) -> TableResult<Table> {
    let folder = store.after(step);
    let p = &store.progress;
    let make = |fill: &dyn Fn(&mut Columns) -> TableResult<()>| -> TableResult<Table> {
        store.cache.make(&folder, p, |part| {
            let mut c = Columns::new(part, p);
            fill(&mut c)?;
            c.list()
        })?;
        store.cache.table(&folder)
    };
    let mut out = match step {
        // SQL reads the table in memory (DataFusion over the batches)
        Step::Sql { .. } => return default_engine().apply(t, step),
        Step::DropNulls { .. } | Step::Filter { .. } => make(&|c| {
            let mask = mask(t, step)?;
            c.need(table_bytes(t)? * mask.true_count() as u64 / t.height().max(1) as u64 * 2)?;
            each(t, c, &|a, push| {
                for (at, len) in parts(a.len()) {
                    push(&filter(&a.slice(at, len), &mask.slice(at, len))?)?;
                }
                Ok(())
            })
        })?,
        Step::Sort { column, descending } => make(&|c| {
            c.need(table_bytes(t)? * 2)?;
            let order = sorted(t, column, *descending)?;
            each(t, c, &|a, push| {
                for rows in order.chunks(ROWS) {
                    push(&take(a, &UInt32Array::from_iter_values(rows.iter().map(|r| *r as u32)), None)?)?;
                }
                Ok(())
            })
        })?,
        Step::FillNullMedian { column } => {
            let names = filled_columns(t, column);
            let made = make(&|c| {
                c.need(names.len() as u64 * t.height() as u64 * 16)?;
                for name in &names {
                    let m = median(t.values(name)?.into_iter().flatten().collect());
                    let mut w = c.add(&Field::new(
                        name,
                        if m.is_some() { DataType::Float64 } else { t.data_type(name)?.clone() },
                        true,
                    ))?;
                    for (at, len) in parts(t.height()) {
                        let part = t.slice(at, len);
                        w.push(&match m {
                            Some(m) => number(part.values(name)?.into_iter().map(|v| v.or(Some(m)))),
                            // A column with no values stays as it is
                            None => part.column(name)?.clone(),
                        })?;
                    }
                    w.finish()?;
                }
                Ok(())
            })?;
            t.with_columns_of(&made)?
        }
        Step::Mutate { left, arith, right, .. } => {
            let name = step.derived().unwrap_or_default();
            let made = make(&|c| {
                c.need(t.height() as u64 * 16)?;
                let mut w = c.add(&Field::new(&name, DataType::Float64, true))?;
                for (at, len) in parts(t.height()) {
                    let part = t.slice(at, len);
                    w.push(&number(
                        part.values(left)?.into_iter().zip(part.values(right)?).map(|(a, b)| arith_of(*arith, a?, b?)),
                    ))?;
                }
                w.finish()
            })?;
            t.with_columns_of(&made)?
        }
        Step::ZScore { column, .. } => {
            let name = step.derived().unwrap_or_default();
            let made = make(&|c| {
                c.need(t.height() as u64 * 16)?;
                let over = |f: &mut dyn FnMut(f64)| -> TableResult<()> {
                    for (at, len) in parts(t.height()) {
                        t.slice(at, len).values(column)?.into_iter().flatten().for_each(&mut *f);
                    }
                    Ok(())
                };
                let (mut n, mut sum) = (0usize, 0.0);
                over(&mut |x| {
                    n += 1;
                    sum += x;
                })?;
                let n = n.max(1) as f64;
                let (mean, mut squares) = (sum / n, 0.0);
                over(&mut |x| squares += (x - mean).powi(2))?;
                let sd = (squares / n).sqrt();
                let z = |x: f64| if sd > 0.0 { (x - mean) / sd } else { 0.0 };
                let mut w = c.add(&Field::new(&name, DataType::Float64, true))?;
                for (at, len) in parts(t.height()) {
                    w.push(&number(t.slice(at, len).values(column)?.into_iter().map(|v| v.map(z))))?;
                }
                w.finish()
            })?;
            t.with_columns_of(&made)?
        }
        // The outcome is a row per group: small
        Step::GroupBy { keys, aggregates } if aggregates.iter().all(|a| a.reduce != Reduce::Median) => {
            return grouped(t, keys, aggregates);
        }
        Step::GroupBy { keys, aggregates } => {
            let mut named: Vec<&str> = Vec::new();
            for c in keys.iter().chain(aggregates.iter().map(|a| &a.column)) {
                if !named.contains(&c.as_str()) {
                    named.push(c);
                }
            }
            return default_engine().apply(&t.select(&named)?, step);
        }
    };
    for name in t.names() {
        if out.has(&name) {
            out.set_meta(&name, t.meta(&name))?;
        }
    }
    out.store = Some(Arc::new(Store { cache: store.cache.clone(), folder, progress: store.progress.clone() }));
    Ok(out)
}

fn number(values: impl Iterator<Item = Option<f64>>) -> ArrayRef {
    Arc::new(Float64Array::from_iter(values))
}

fn arith_of(arith: ArithOp, a: f64, b: f64) -> Option<f64> {
    let x = match arith {
        ArithOp::Add => a + b,
        ArithOp::Sub => a - b,
        ArithOp::Mul => a * b,
        ArithOp::Div => a / b,
    };
    x.is_finite().then_some(x)
}

fn mask(t: &Table, step: &Step) -> TableResult<BooleanArray> {
    let mut all = arrow::array::BooleanBufferBuilder::new(t.height());
    for (at, len) in parts(t.height()) {
        all.append_buffer(kept(&t.slice(at, len), step)?.values());
    }
    Ok(BooleanArray::new(all.finish(), None))
}

type Push<'a> = &'a mut dyn FnMut(&ArrayRef) -> TableResult<()>;

/// Writes every column, a column at a time: `of` pushes what it becomes.
fn each(t: &Table, c: &mut Columns, of: &dyn Fn(&ArrayRef, Push) -> TableResult<()>) -> TableResult<()> {
    for name in t.names() {
        let a = t.column(&name)?;
        let mut w = c.add(&Field::new(&name, a.data_type().clone(), true))?;
        of(a, &mut |part| w.push(part))?;
        w.finish()?;
    }
    Ok(())
}

/// The bytes its columns take.
fn table_bytes(t: &Table) -> TableResult<u64> {
    t.names().iter().map(|n| Ok(column_bytes(t.column(n)?))).sum()
}

fn column_bytes(a: &ArrayRef) -> u64 {
    let fixed = a.len() as u64 * row_bytes(a.data_type());
    match a.data_type() {
        DataType::LargeUtf8 | DataType::Utf8 | DataType::Utf8View => a.get_buffer_memory_size() as u64 + fixed,
        _ => fixed,
    }
}

/// One row per group, reading a batch at a time.
fn grouped(t: &Table, keys: &[String], aggregates: &[crate::Aggregate]) -> TableResult<Table> {
    #[derive(Clone, Copy)]
    struct Sum {
        n: f64,
        sum: f64,
        min: f64,
        max: f64,
    }
    let zero = Sum { n: 0.0, sum: 0.0, min: f64::INFINITY, max: f64::NEG_INFINITY };
    let mut index: std::collections::HashMap<Vec<Option<String>>, usize> = Default::default();
    let mut first: Vec<usize> = Vec::new();
    let mut sums: Vec<Vec<Sum>> = vec![Vec::new(); aggregates.len()];
    for (at, len) in parts(t.height()) {
        let part = t.slice(at, len);
        let text: Vec<Vec<Option<String>>> = keys.iter().map(|k| part.text(k)).collect::<TableResult<_>>()?;
        let values: Vec<Vec<Option<f64>>> =
            aggregates.iter().map(|a| part.values(&a.column)).collect::<TableResult<_>>()?;
        for row in 0..len {
            let key: Vec<Option<String>> = text.iter().map(|c| c[row].clone()).collect();
            let g = *index.entry(key).or_insert_with(|| {
                first.push(at + row);
                sums.iter_mut().for_each(|s| s.push(zero));
                first.len() - 1
            });
            for (s, v) in sums.iter_mut().zip(&values) {
                if let Some(x) = v[row] {
                    let s = &mut s[g];
                    *s = Sum { n: s.n + 1.0, sum: s.sum + x, min: s.min.min(x), max: s.max.max(x) };
                }
            }
        }
    }
    let by: Vec<&str> = keys.iter().map(String::as_str).collect();
    let mut out = t.select(&by)?.take(&first)?;
    for (a, sums) in aggregates.iter().zip(&sums) {
        let of = |s: &Sum| match a.reduce {
            Reduce::Sum => Some(s.sum),
            Reduce::Count => Some(s.n),
            _ if s.n == 0.0 => None,
            Reduce::Mean => Some(s.sum / s.n),
            Reduce::Min => Some(s.min),
            Reduce::Max | Reduce::Median => Some(s.max),
        };
        let made = ColumnData::OptF64(sums.iter().map(of).collect());
        out = out.with_columns_of(&Table::from_columns(vec![(a.output().as_str(), made)])?)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::super::open::tests::dir;
    use super::super::open_now;
    use super::*;
    use crate::engine::tests::{same, steps, table};
    use crate::engine::{ArrowEngine, Engine as _};

    /// In batches, every step gives what the Arrow engine gives, and leaves the opened file alone.
    #[test]
    fn steps_in_batches_agree() {
        let d = dir("steps");
        // More rows than a batch
        let one = table();
        let rows: Vec<usize> = (0..ROWS + 1000).map(|r| r % one.height()).collect();
        let t = one.take(&rows).unwrap();
        let path = d.join("t.parquet");
        crate::parquet::write_parquet_file(&t, &path, crate::Compression::default()).unwrap();
        let raw = std::fs::read(&path).unwrap();
        let cache = Cache::new(d.join("cache"));
        let m = open_now(&path, &cache, &Progress::default()).unwrap();
        for step in steps() {
            let want = ArrowEngine.apply(&t, &step).unwrap();
            same(&want, &m.apply(&step).unwrap(), &format!("in batches: {step:?}"));
            same(&want, &m.apply(&step).unwrap(), &format!("again: {step:?}"));
        }
        // One after another
        let (a, b) =
            (Step::DropNulls { column: Some("x".into()) }, Step::Sort { column: "x".into(), descending: true });
        let want = ArrowEngine.apply(&ArrowEngine.apply(&t, &a).unwrap(), &b).unwrap();
        same(&want, &m.apply(&a).unwrap().apply(&b).unwrap(), "two steps");
        assert!(m.apply(&Step::ZScore { column: "g".into(), alias: String::new() }).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
