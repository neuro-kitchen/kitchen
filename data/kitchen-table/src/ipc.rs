//! A table as Arrow IPC bytes (the stream format: a schema, then record batches), on every target:
//! what a runtime sends a screen for the rows it shows (`table.range`). Roles, units and labels
//! travel in the fields' metadata, as in Parquet.

use std::io::Cursor;

use arrow::compute::concat_batches;
use arrow::ipc::reader::StreamReader;
use arrow::ipc::writer::StreamWriter;

use crate::{Table, TableResult};

/// `table` as Arrow IPC stream bytes (one record batch).
pub fn to_ipc(table: &Table) -> TableResult<Vec<u8>> {
    let batch = table.to_batch()?;
    let mut out = Vec::new();
    {
        let mut w = StreamWriter::try_new(&mut out, &batch.schema())?;
        w.write(&batch)?;
        w.finish()?;
    }
    Ok(out)
}

/// The table in Arrow IPC stream `bytes`.
pub fn from_ipc(bytes: &[u8]) -> TableResult<Table> {
    let reader = StreamReader::try_new(Cursor::new(bytes), None)?;
    let schema = reader.schema();
    let batches = reader.collect::<Result<Vec<_>, _>>()?;
    Ok(Table::new(concat_batches(&schema, &batches)?))
}

impl Table {
    /// The table as Arrow IPC stream bytes ([`to_ipc`]).
    pub fn to_ipc(&self) -> TableResult<Vec<u8>> {
        to_ipc(self)
    }

    /// The table in Arrow IPC stream bytes ([`from_ipc`]).
    pub fn from_ipc(bytes: &[u8]) -> TableResult<Table> {
        from_ipc(bytes)
    }
}

#[cfg(test)]
mod tests {
    use crate::{ColumnData, ColumnMeta, Role, Table};

    #[test]
    fn a_table_round_trips_as_ipc_with_its_meta() {
        let mut t = Table::from_columns(vec![
            ("rate", ColumnData::F64(vec![1.5, f64::NAN, 3.0])),
            ("group", ColumnData::Text(["a", "b", "a"].map(String::from).to_vec())),
        ])
        .unwrap();
        t.set_meta("rate", ColumnMeta { role: Role::Measure, unit: Some("Hz".into()), label: None }).unwrap();
        let back = Table::from_ipc(&t.slice(1, 2).to_ipc().unwrap()).unwrap();
        assert_eq!(back.height(), 2);
        assert_eq!(back.labels("group").unwrap(), ["b", "a"]);
        assert_eq!(back.axis_label("rate"), "rate (Hz)");
    }
}
