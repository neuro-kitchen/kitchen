//! The program a runtime is in sees every run, whoever started it, and what it says.

use std::path::Path;
use std::sync::Arc;

use kitchen_client::{
    Answer, AppRun, Caller, Cancel, Change, Job, Local, Made, Method, Produced, Reach, Request, RunState, Runner,
    Runtime as _, RuntimeError, Told, Watched,
};
use kitchen_contract::{Catalog, ParamValue};
use serde_json::{Value, json};

/// Its one call says what it does in two stages.
struct Works;

impl Runner for Works {
    fn run(&self, _: &Job, _: &Cancel, _: &mut dyn FnMut(usize, usize)) -> Result<Vec<Produced>, String> {
        Err("it runs no operation".into())
    }

    fn methods(&self) -> Vec<Method> {
        let (name, summary, any) = ("work".into(), "Works".into(), json!({}));
        vec![Method { name, summary, changes: true, starts_run: true, takes: any.clone(), gives: any }]
    }

    fn app_start(&self, _: &Caller, _: Reach, _: &Path, _: &str, body: Value) -> Result<AppRun, RuntimeError> {
        let run = AppRun::telling(|_, tell| {
            tell(Told::Stage { step: 1, steps: 2, name: "read".into() });
            tell(Told::Doing("reading 1".into()));
            tell(Told::Doing("reading 2".into()));
            tell(Told::Pieces { done: 1, pieces: 2 });
            tell(Told::Stage { step: 2, steps: 2, name: "write".into() });
            tell(Told::Log("written".into()));
            Ok(Made::nothing())
        });
        Ok(run.with("what", ParamValue::Text(body.to_string())))
    }
}

#[test]
fn the_program_hears_of_a_clients_run_and_what_it_says() {
    let dir = std::env::temp_dir().join(format!("kitchen-client-runs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let local = Local::new("dspk", Catalog::new([]), &dir, Arc::new(Works), 1).unwrap();
    let every = local.watch_runs();
    let ana = Caller::new("Ana", "mcp");
    let work = Request::AppCall { method: "work".into(), body: json!(3) };
    let Answer::AppAnswer { body } = local.call_from_client(&ana, work).unwrap() else { panic!("no run") };
    let run = body["run"].as_str().unwrap().to_string();
    let named = local.subscribe(&ana, Watched { runs: vec![run.clone()], ..Default::default() }).unwrap();

    let mut heard = 0;
    while let Some(event) = every.recv() {
        let Change::Run { run: of, state } = event.change else { panic!("only runs are told of") };
        assert_eq!(of, run);
        heard += 1;
        if matches!(state, RunState::Ended { .. }) {
            break;
        }
    }
    assert_eq!(heard, 8, "it began, six times it told something, it ended");
    let of = local.run_of(&run).unwrap();
    assert_eq!((of.op.as_str(), of.caller, &of.params["what"]), ("work", ana, &ParamValue::Text("3".into())));

    let stage = |step, name: &str| Told::Stage { step, steps: 2, name: name.into() };
    let (told, seen) = local.told(&run, 0);
    let all = [stage(1, "read"), stage(2, "write"), Told::Log("written".into()), Told::Doing("reading 2".into())];
    assert_eq!((told, seen), (all.to_vec(), 3));
    assert_eq!(local.told(&run, 2), (all[2..].to_vec(), 3), "what came since");

    // Whoever watches the run by its id is told where it is, not that it said something
    let mut states = Vec::new();
    while let Some(event) = named.recv() {
        let Change::Run { state, .. } = event.change else { panic!("only the run") };
        states.push(state.clone());
        if matches!(state, RunState::Ended { .. }) {
            break;
        }
    }
    assert!(states.len() <= 4, "{states:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
