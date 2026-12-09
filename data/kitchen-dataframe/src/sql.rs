//! SQL Steps ([`crate::Step::Sql`]): the table is `t` to DataFusion, which answers with Arrow
//! batches; columns that keep their name keep their role, unit and label. Feature `sql`.

use crate::{Table, TableError, TableResult};

/// The table after `query` (over `t`).
#[cfg(all(feature = "sql", not(target_arch = "wasm32")))]
pub(crate) fn run(table: &Table, query: &str) -> TableResult<Table> {
    use datafusion::prelude::{SessionConfig, SessionContext};
    let e = |e: datafusion::error::DataFusionError| TableError::Sql(e.to_string());
    let ctx = SessionContext::new_with_config(SessionConfig::new().with_target_partitions(1));
    ctx.register_batch("t", table.to_batch()?).map_err(e)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|err| TableError::Sql(format!("no runtime for the query: {err}")))?;
    let (schema, batches) = runtime
        .block_on(async {
            let df = ctx.sql(query).await?;
            let schema = std::sync::Arc::new(df.schema().as_arrow().clone());
            Ok::<_, datafusion::error::DataFusionError>((schema, df.collect().await?))
        })
        .map_err(e)?;
    let mut out = Table::new(arrow::compute::concat_batches(&schema, &batches)?);
    for name in out.names() {
        if table.has(&name) {
            out.set_meta(&name, table.meta(&name))?;
        }
    }
    Ok(out)
}

/// `query` over `tables`, each there by its name (a Console's SQL cell: `SELECT … FROM cells JOIN
/// units …`).
#[cfg(all(feature = "sql", not(target_arch = "wasm32")))]
pub fn query(tables: &[(String, Table)], query: &str) -> TableResult<Table> {
    use datafusion::prelude::{SessionConfig, SessionContext};
    let e = |e: datafusion::error::DataFusionError| TableError::Sql(e.to_string());
    let ctx = SessionContext::new_with_config(SessionConfig::new().with_target_partitions(1));
    for (name, table) in tables {
        ctx.register_batch(name.as_str(), table.to_batch()?).map_err(e)?;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|err| TableError::Sql(format!("no runtime for the query: {err}")))?;
    let (schema, batches) = runtime
        .block_on(async {
            let df = ctx.sql(query).await?;
            let schema = std::sync::Arc::new(df.schema().as_arrow().clone());
            Ok::<_, datafusion::error::DataFusionError>((schema, df.collect().await?))
        })
        .map_err(e)?;
    Ok(Table::new(arrow::compute::concat_batches(&schema, &batches)?))
}

/// This build has no SQL.
#[cfg(not(all(feature = "sql", not(target_arch = "wasm32"))))]
pub fn query(_: &[(String, Table)], _: &str) -> TableResult<Table> {
    Err(TableError::Sql("this build has no SQL (kitchen-dataframe feature `sql`)".into()))
}

/// This build has no SQL.
#[cfg(not(all(feature = "sql", not(target_arch = "wasm32"))))]
pub(crate) fn run(_: &Table, _: &str) -> TableResult<Table> {
    Err(TableError::Sql("this build has no SQL (kitchen-dataframe feature `sql`)".into()))
}

#[cfg(all(test, feature = "sql", not(target_arch = "wasm32")))]
mod tests {
    use crate::{ColumnData, ColumnMeta, Role, Step, Table};

    #[test]
    fn a_query_groups_and_keeps_column_meta() {
        let t = Table::from_columns(vec![
            ("class", ColumnData::Text(["Tumor", "Stroma", "Tumor"].map(String::from).to_vec())),
            ("area", ColumnData::F64(vec![10.0, 4.0, 20.0])),
        ])
        .unwrap()
        .with_meta("area", ColumnMeta::role(Role::Measure).unit("µm²"))
        .unwrap();
        let q = Step::Sql { query: "SELECT class, avg(area) AS area FROM t GROUP BY class ORDER BY class".into() };
        let out = t.apply(&q).unwrap();
        assert_eq!(out.height(), 2);
        assert_eq!(out.text("class").unwrap(), [Some("Stroma".to_string()), Some("Tumor".to_string())]);
        assert_eq!(out.values("area").unwrap(), [Some(4.0), Some(15.0)]);
        assert_eq!(out.meta("area").unit.as_deref(), Some("µm²"));
        assert!(t.apply(&Step::Sql { query: "SELECT nope FROM t".into() }).is_err());
    }

    #[test]
    fn a_query_joins_tables_by_name() {
        let cells = Table::from_columns(vec![("unit", ColumnData::I64(vec![1, 2, 1]))]).unwrap();
        let units = Table::from_columns(vec![
            ("unit", ColumnData::I64(vec![1, 2])),
            ("label", ColumnData::Text(vec!["good".into(), "mua".into()])),
        ])
        .unwrap();
        let q = "SELECT label, count(*) AS n FROM cells JOIN units USING (unit) GROUP BY label ORDER BY label";
        let out = super::query(&[("cells".into(), cells), ("units".into(), units)], q).unwrap();
        assert_eq!(out.text("label").unwrap(), [Some("good".to_string()), Some("mua".to_string())]);
        assert_eq!(out.values("n").unwrap(), [Some(2.0), Some(1.0)]);
    }
}
