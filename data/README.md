# data/

The waist of the architecture, and the tables every app shows data in: types, ops, results and
run records, pipelines, and checking, as
the [standard](../standard/README.md) writes them. Depends on nothing of ours (serde and schemars
only), does no I/O and draws nothing.

- [`kitchen-contract`](kitchen-contract/): types and formats, ops, the catalog, pipelines and
  their check, content ids, run records and run keys. Born in phase 2, step 2, from
  kitchen-pipeline's and kitchen-artifacts' types, merged; the JSON Schemas in
  [`standard/schemas/`](../standard/schemas/) are generated from it, and the standard's examples
  ([`standard/examples/fixtures/`](../standard/examples/fixtures/)) are its tests.
- [`kitchen-table`](kitchen-table/): one table for lucem, garnish and dsp-kitchen on Arrow
  arrays (each column's role, unit and label), the table view, row order and Parquet; arrow
  compute kernels on every target (wasm32 too) and Polars on native (feature `polars`). Born in
  0.0.12 from lucem-table, garnish-core's table and dspk-table.
