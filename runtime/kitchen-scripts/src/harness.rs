// The program compiled around a Rust script (kitchen-pipeline). The script is included as the
// module `user` and declares, after its `// kitchen:` header lines:
//
//     pub fn run(inputs: &Inputs, params: &Params) -> Result<Array, String>
//
// or, over tables (garnish),
//
//     pub fn run(inputs: &Inputs, params: &Params) -> Result<Table, String>
//
// `inputs.table("table")?` is a Table (number and text columns, by name, mapped: not copied).
// `inputs.get("image")?` is an Array (float32, any shape: `[h, w]`, `[channels, samples]`);
// `params.number("sigma")?`, `params.text("mode")?`. The result is the script's first output.
// The program is run with the call's folder: it reads `meta.txt` and the `.npy` inputs there and
// writes the result. Standard library only.

#![allow(dead_code)]

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::{Arc, OnceLock};

/// An n-dimensional array of float32, in row-major order.
#[derive(Clone, Debug, PartialEq)]
pub struct Array {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
}

impl Array {
    /// `data` with `shape` (their sizes must agree).
    pub fn new(shape: Vec<usize>, data: Vec<f32>) -> Result<Array, String> {
        if shape.iter().product::<usize>() != data.len() {
            return Err(format!("shape {shape:?} holds {} values, not {}", shape.iter().product::<usize>(), data.len()));
        }
        Ok(Array { shape, data })
    }

    /// Zeros of `shape`.
    pub fn zeros(shape: Vec<usize>) -> Array {
        let n = shape.iter().product();
        Array { shape, data: vec![0.0; n] }
    }

    /// `data` with this array's shape.
    pub fn like(&self, data: Vec<f32>) -> Result<Array, String> {
        Array::new(self.shape.clone(), data)
    }

    /// The number of values.
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

/// A file mapped read-only: its parts are loaded when read, and not copied.
struct Map {
    at: *const u8,
    len: usize,
}

// Read-only memory, kept until the last column of it goes
unsafe impl Send for Map {}
unsafe impl Sync for Map {}

#[cfg(all(unix, target_pointer_width = "64"))]
mod sys {
    use std::ffi::{c_int, c_void};
    unsafe extern "C" {
        pub fn mmap(at: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
        pub fn munmap(at: *mut c_void, len: usize) -> c_int;
    }
}

impl Map {
    #[cfg(all(unix, target_pointer_width = "64"))]
    fn open(path: &str) -> Result<Map, String> {
        use std::os::fd::AsRawFd as _;
        let file = std::fs::File::open(path).map_err(|e| format!("{path}: {e}"))?;
        let len = file.metadata().map_err(|e| format!("{path}: {e}"))?.len() as usize;
        // PROT_READ, MAP_PRIVATE
        let at = unsafe { sys::mmap(std::ptr::null_mut(), len, 1, 2, file.as_raw_fd(), 0) };
        if at as isize == -1 {
            return Err(format!("{path}: {}", std::io::Error::last_os_error()));
        }
        Ok(Map { at: at as *const u8, len })
    }

    // Elsewhere it is read, into memory aligned for numbers
    #[cfg(not(all(unix, target_pointer_width = "64")))]
    fn open(path: &str) -> Result<Map, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let mut words = vec![0u64; bytes.len().div_ceil(8)].into_boxed_slice();
        let at = words.as_mut_ptr() as *mut u8;
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len()) };
        std::mem::forget(words);
        Ok(Map { at, len: bytes.len() })
    }

    /// `len` values of 8 bytes, or bytes, from `start`.
    fn part<T: Copy>(&self, start: usize, len: usize) -> Result<&[T], String> {
        let size = std::mem::size_of::<T>();
        if len == 0 {
            return Ok(&[]);
        }
        if start % size != 0 || len.checked_mul(size).and_then(|n| n.checked_add(start)).is_none_or(|end| end > self.len) {
            return Err("a column past its file's end".into());
        }
        Ok(unsafe { std::slice::from_raw_parts(self.at.add(start) as *const T, len) })
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        #[cfg(all(unix, target_pointer_width = "64"))]
        unsafe {
            sys::munmap(self.at as *mut _, self.len);
        }
        #[cfg(not(all(unix, target_pointer_width = "64")))]
        unsafe {
            let words = std::ptr::slice_from_raw_parts_mut(self.at as *mut u64, self.len.div_ceil(8));
            drop(Box::from_raw(words));
        }
    }
}

/// A column's numbers, used as a `&[f64]`: mapped from a file, or made (`vec.into()`).
#[derive(Clone)]
pub struct Numbers(NumbersOf);

#[derive(Clone)]
enum NumbersOf {
    Made(Vec<f64>),
    Mapped(Arc<Map>, usize, usize),
}

impl std::ops::Deref for Numbers {
    type Target = [f64];
    fn deref(&self) -> &[f64] {
        match &self.0 {
            NumbersOf::Made(v) => v,
            // Checked when it was mapped
            NumbersOf::Mapped(m, start, len) => m.part(*start, *len).unwrap_or(&[]),
        }
    }
}

impl From<Vec<f64>> for Numbers {
    fn from(v: Vec<f64>) -> Self {
        Numbers(NumbersOf::Made(v))
    }
}

impl FromIterator<f64> for Numbers {
    fn from_iter<I: IntoIterator<Item = f64>>(it: I) -> Self {
        it.into_iter().collect::<Vec<_>>().into()
    }
}

impl PartialEq for Numbers {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl std::fmt::Debug for Numbers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

/// A column's texts, mapped from a file, or made (`vec.into()`). `t[i]` is used as a `str`; the first
/// `t[i]` lists where every text is (16 bytes a row), which `get` and `iter` do not need.
pub struct Texts(TextsOf, OnceLock<Vec<Text>>);

impl Clone for Texts {
    // The list points into this column: the clone makes its own
    fn clone(&self) -> Self {
        Texts(self.0.clone(), OnceLock::new())
    }
}

/// A text of a column, used as a `str`. It cannot be taken out of its column.
pub struct Text(*const str);

// Read-only memory of the column that holds it
unsafe impl Send for Text {}
unsafe impl Sync for Text {}

impl std::ops::Deref for Text {
    type Target = str;
    fn deref(&self) -> &str {
        unsafe { &*self.0 }
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        **self == **other
    }
}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        **self == *other
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        **self == **other
    }
}

impl PartialEq<String> for Text {
    fn eq(&self, other: &String) -> bool {
        **self == **other
    }
}

#[derive(Clone)]
enum TextsOf {
    Made(Vec<String>),
    /// The text's start and length, then the offsets' start and the rows.
    Mapped(Arc<Map>, [usize; 4]),
}

impl Texts {
    /// Its rows.
    pub fn len(&self) -> usize {
        match &self.0 {
            TextsOf::Made(v) => v.len(),
            TextsOf::Mapped(_, p) => p[3],
        }
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The text at row `i`.
    pub fn get(&self, i: usize) -> Option<&str> {
        match &self.0 {
            TextsOf::Made(v) => v.get(i).map(String::as_str),
            TextsOf::Mapped(m, [start, len, offsets, rows]) => {
                let at = m.part::<i64>(*offsets, rows + 1).ok()?;
                let (from, to) = (*at.get(i)? as usize, *at.get(i + 1)? as usize);
                std::str::from_utf8(m.part::<u8>(*start, *len).ok()?.get(from..to)?).ok()
            }
        }
    }

    /// Its texts, in order.
    pub fn iter(&self) -> impl Iterator<Item = &str> + '_ {
        (0..self.len()).map(|i| self.get(i).unwrap_or(""))
    }
}

impl std::ops::Index<usize> for Texts {
    type Output = Text;
    fn index(&self, i: usize) -> &Text {
        let all = self.1.get_or_init(|| self.iter().map(|t| Text(t)).collect());
        all.get(i).unwrap_or_else(|| panic!("no text at row {i} of {}", self.len()))
    }
}

impl From<Vec<String>> for Texts {
    fn from(v: Vec<String>) -> Self {
        Texts(TextsOf::Made(v), OnceLock::new())
    }
}

impl FromIterator<String> for Texts {
    fn from_iter<I: IntoIterator<Item = String>>(it: I) -> Self {
        it.into_iter().collect::<Vec<_>>().into()
    }
}

impl PartialEq for Texts {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl std::fmt::Debug for Texts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// A table's column. A missing number is NaN, a missing text is empty.
#[derive(Clone, Debug, PartialEq)]
pub enum Column {
    Number(Numbers),
    Text(Texts),
}

impl From<Vec<f64>> for Column {
    fn from(v: Vec<f64>) -> Self {
        Column::Number(v.into())
    }
}

impl From<Vec<String>> for Column {
    fn from(v: Vec<String>) -> Self {
        Column::Text(v.into())
    }
}

impl Column {
    /// Its rows.
    pub fn len(&self) -> usize {
        match self {
            Column::Number(v) => v.len(),
            Column::Text(v) => v.len(),
        }
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A table: named columns of the same length.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub columns: Vec<(String, Column)>,
}

impl Table {
    /// An empty table.
    pub fn new() -> Table {
        Table::default()
    }

    /// Its rows.
    pub fn rows(&self) -> usize {
        self.columns.first().map(|(_, c)| c.len()).unwrap_or(0)
    }

    /// The column `name`.
    pub fn column(&self, name: &str) -> Result<&Column, String> {
        self.columns.iter().find(|(n, _)| n == name).map(|(_, c)| c).ok_or_else(|| format!("no column {name}"))
    }

    /// The numbers of column `name`.
    pub fn number(&self, name: &str) -> Result<&[f64], String> {
        match self.column(name)? {
            Column::Number(v) => Ok(v),
            Column::Text(_) => Err(format!("{name} holds text")),
        }
    }

    /// The texts of column `name`.
    pub fn text(&self, name: &str) -> Result<&Texts, String> {
        match self.column(name)? {
            Column::Text(v) => Ok(v),
            Column::Number(_) => Err(format!("{name} holds numbers")),
        }
    }

    /// With column `name` added (or replaced).
    pub fn with(mut self, name: &str, column: impl Into<Column>) -> Table {
        let column = column.into();
        match self.columns.iter_mut().find(|(n, _)| n == name) {
            Some((_, c)) => *c = column,
            None => self.columns.push((name.to_string(), column)),
        }
        self
    }

    /// The rows for which `keep` is true (by row number).
    pub fn filter(&self, keep: impl Fn(usize) -> bool) -> Table {
        let rows: Vec<usize> = (0..self.rows()).filter(|i| keep(*i)).collect();
        let columns = self.columns.iter().map(|(n, c)| {
            let c = match c {
                Column::Number(v) => Column::Number(rows.iter().map(|i| v[*i]).collect()),
                Column::Text(v) => Column::Text(rows.iter().map(|i| v.get(*i).unwrap_or("").to_string()).collect()),
            };
            (n.clone(), c)
        });
        Table { columns: columns.collect() }
    }
}

/// A column's line: its table, its kind, where its values and offsets are (start and length, in
/// bytes), its file and its name, with tabs between.
fn read_column(line: &str) -> Result<(String, String, Column), String> {
    let f: Vec<&str> = line.split('\t').collect();
    let [_, table, kind, v0, v1, o0, o1, file, name] = f[..] else { return Err(format!("not a column: {line}")) };
    let n = |s: &str| s.parse::<usize>().map_err(|e| format!("{line}: {e}"));
    let map = Arc::new(Map::open(file)?);
    let column = if kind == "number" {
        let (start, len) = (n(v0)?, n(v1)? / 8);
        map.part::<f64>(start, len)?;
        Column::Number(Numbers(NumbersOf::Mapped(map, start, len)))
    } else {
        let (start, len, offsets, rows) = (n(v0)?, n(v1)?, n(o0)?, (n(o1)? / 8).saturating_sub(1));
        map.part::<u8>(start, len)?;
        map.part::<i64>(offsets, rows + 1)?;
        Column::Text(Texts(TextsOf::Mapped(map, [start, len, offsets, rows]), OnceLock::new()))
    };
    Ok((table.to_string(), name.to_string(), column))
}

/// The tables of a list: a `table` line each, and a `column` line for each of their columns.
fn read_tables(list: &str) -> Result<HashMap<String, Table>, String> {
    let mut tables: HashMap<String, Table> = HashMap::new();
    for line in list.lines() {
        if let Some(name) = line.strip_prefix("table\t") {
            tables.entry(name.to_string()).or_default();
        } else if line.starts_with("column\t") {
            let (table, name, column) = read_column(line)?;
            tables.entry(table).or_default().columns.push((name, column));
        }
    }
    Ok(tables)
}

fn csv_field(s: &str) -> String {
    if s.contains(['"', ',', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

fn write_table(path: &std::path::Path, t: &Table) -> Result<(), String> {
    if let Some((n, c)) = t.columns.iter().find(|(_, c)| c.len() != t.rows()) {
        return Err(format!("column {n} has {} rows, the table {}", c.len(), t.rows()));
    }
    let err = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut out = std::io::BufWriter::new(std::fs::File::create(path).map_err(err)?);
    writeln!(out, "{}", t.columns.iter().map(|(n, _)| csv_field(n)).collect::<Vec<_>>().join(",")).map_err(err)?;
    for i in 0..t.rows() {
        let row = t.columns.iter().map(|(_, c)| match c {
            Column::Number(v) if v[i].is_nan() => String::new(),
            Column::Number(v) => v[i].to_string(),
            Column::Text(v) => csv_field(v.get(i).unwrap_or("")),
        });
        writeln!(out, "{}", row.collect::<Vec<_>>().join(",")).map_err(err)?;
    }
    out.flush().map_err(err)
}

/// What `run` may give.
pub trait Output {
    fn write(&self, path: &std::path::Path) -> Result<(), String>;
}

impl Output for Array {
    fn write(&self, path: &std::path::Path) -> Result<(), String> {
        write_npy(path, self)
    }
}

impl Output for Table {
    fn write(&self, path: &std::path::Path) -> Result<(), String> {
        write_table(path, self)
    }
}

/// The script's inputs, by port name.
pub struct Inputs(HashMap<String, Array>, HashMap<String, Table>);

impl Inputs {
    /// The input `name`.
    pub fn get(&self, name: &str) -> Result<&Array, String> {
        self.0.get(name).ok_or_else(|| format!("no input {name}"))
    }

    /// The table `name`.
    pub fn table(&self, name: &str) -> Result<&Table, String> {
        self.1.get(name).ok_or_else(|| format!("no table {name}"))
    }

    /// The input `name`, if connected (optional inputs).
    pub fn maybe(&self, name: &str) -> Option<&Array> {
        self.0.get(name)
    }
}

/// The script's parameters.
pub struct Params {
    numbers: HashMap<String, f64>,
    texts: HashMap<String, String>,
}

impl Params {
    /// The number (or whole number, or switch as 0/1) `name`.
    pub fn number(&self, name: &str) -> Result<f64, String> {
        self.numbers.get(name).copied().ok_or_else(|| format!("no number {name}"))
    }

    /// The text (or choice) `name`.
    pub fn text(&self, name: &str) -> Result<&str, String> {
        self.texts.get(name).map(String::as_str).ok_or_else(|| format!("no text {name}"))
    }
}

fn read_npy(path: &std::path::Path) -> Result<Array, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() < 10 || &bytes[..6] != b"\x93NUMPY" {
        return Err(format!("{}: not an .npy file", path.display()));
    }
    let (len, start) = if bytes[6] == 1 { (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10) } else { (u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize, 12) };
    let header = std::str::from_utf8(&bytes[start..start + len]).map_err(|e| e.to_string())?;
    let field = |key: &str| -> Option<&str> {
        let at = header.find(&format!("'{key}'"))? + key.len() + 2;
        let rest = header[at..].trim_start().strip_prefix(':')?.trim_start();
        Some(rest)
    };
    let descr = field("descr").and_then(|r| r.strip_prefix('\'')).and_then(|r| r.split('\'').next()).ok_or("no descr")?;
    if field("fortran_order").is_some_and(|r| r.starts_with("True")) {
        return Err("Fortran-ordered arrays are not read: save with np.ascontiguousarray".into());
    }
    let shape_text = field("shape").and_then(|r| r.strip_prefix('(')).and_then(|r| r.split(')').next()).ok_or("no shape")?;
    let shape: Vec<usize> = shape_text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| s.parse::<usize>().map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
    let body = &bytes[start + len..];
    let data: Vec<f32> = match descr {
        "<f4" => body.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
        "<f8" => body.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap()) as f32).collect(),
        "<u4" => body.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32).collect(),
        "<i4" => body.chunks_exact(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32).collect(),
        "<u2" => body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]) as f32).collect(),
        "<i2" => body.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32).collect(),
        "|u1" | "|b1" => body.iter().map(|b| *b as f32).collect(),
        other => return Err(format!("{}: arrays of {other} are not read", path.display())),
    };
    Array::new(shape, data)
}

fn write_npy(path: &std::path::Path, a: &Array) -> Result<(), String> {
    let shape = match a.shape.len() {
        1 => format!("({},)", a.shape[0]),
        _ => format!("({})", a.shape.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ")),
    };
    let mut header = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': {shape}, }}");
    while (10 + header.len() + 1) % 64 != 0 {
        header.push(' ');
    }
    header.push('\n');
    let mut f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    f.write_all(b"\x93NUMPY\x01\x00").map_err(|e| e.to_string())?;
    f.write_all(&(header.len() as u16).to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(header.as_bytes()).map_err(|e| e.to_string())?;
    let mut body = Vec::with_capacity(a.data.len() * 4);
    for v in &a.data {
        body.extend_from_slice(&v.to_le_bytes());
    }
    f.write_all(&body).map_err(|e| e.to_string())
}
