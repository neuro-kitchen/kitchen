//! SQL cells in the Console: the query runs by the SQL program found ([`super::run`]) over the
//! app's tables and the earlier answers; its answer is kept as `q1`, `q2`… for later SQL cells
//! and handed to the app (Python and the Variables panel see it).

use crate::console::{Answer, CellOutput, Console, Sent, Variables};

impl Console {
    pub(crate) fn run_sql(&mut self, code: &str, variables: &dyn Variables) -> Result<CellOutput, String> {
        let name = format!("q{}", self.answers.len() + 1);
        let (table, took) = super::run(code, variables, &self.answers, &self.dir)?;
        let file = self.dir.join("results").join(format!("{name}.arrow"));
        super::write(&table, &file)?;
        let table = std::sync::Arc::new(table);
        self.answers.push((name.clone(), table.clone()));
        Ok(CellOutput {
            ok: true,
            text: format!("{name}: {} rows · {} ms", table.height(), took.as_millis()),
            sent: vec![Sent { name: name.clone(), file }],
            answer: Some(Answer { name, table }),
            ..CellOutput::default()
        })
    }
}
