//! Tables a runtime keeps open for a screen (`table.open`, `table.range`, `table.close`): the
//! screen holds a [`TableInfo`] and asks for the rows it shows, never the whole table. The table
//! itself (read, mapped, its steps applied) stays where the work is: the app's runtime in process,
//! a server, or a page's own worker.

use serde::{Deserialize, Serialize};

/// An open table, as a screen needs it before any row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TableInfo {
    /// The id the runtime gave it: `table.range` and `table.close` name it.
    pub id: String,
    /// Its name (the file's, without the folder).
    pub name: String,
    /// Its rows.
    pub rows: u64,
    /// Its columns, in order.
    pub columns: Vec<TableColumn>,
    /// The app's own description (the raw file's state, what was left out), as JSON.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub extra: serde_json::Value,
}

/// One column of an open table.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TableColumn {
    /// Its name.
    pub name: String,
    /// Its Arrow type, as Arrow writes it (`Float64`, `Utf8`, …).
    pub dtype: String,
    /// Whether it holds numbers.
    pub numeric: bool,
    /// Its role (`value`, `group`, `id`, …), as the app names roles.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    /// Its unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Its label on axes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Rows of an open table.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TableRows {
    /// The first row's place in the (sorted, filtered) view.
    pub start: u64,
    /// The rows in the view: the table's, or fewer when the view filters.
    pub total: u64,
    /// The rows: one Arrow IPC stream (a schema, one record batch).
    pub ipc: Vec<u8>,
    /// How they travel on the wire (as asked); in process, unused.
    #[serde(default)]
    pub compression: String,
}
