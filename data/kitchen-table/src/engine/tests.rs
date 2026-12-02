use super::*;
use crate::{Aggregate, ArithOp, ColumnData, ColumnMeta, FilterCmp, Role};

pub(crate) fn table() -> Table {
    let text = |v: [Option<&str>; 6]| ColumnData::OptText(v.iter().map(|s| s.map(String::from)).collect());
    Table::from_columns(vec![
        ("g", text([Some("b"), Some("a"), Some("b"), None, Some("a"), Some("c")])),
        ("x", ColumnData::OptF64(vec![Some(2.0), None, Some(-1.0), Some(f64::NAN), Some(4.0), Some(2.0)])),
        ("n", ColumnData::I64(vec![1, 0, 3, 4, 5, 6])),
        ("same", ColumnData::F64(vec![7.0; 6])),
        ("ok", ColumnData::Bool(vec![true, false, true, false, true, false])),
    ])
    .unwrap()
    .with_meta("x", ColumnMeta::role(Role::Measure).unit("Hz"))
    .unwrap()
}

pub(crate) fn steps() -> Vec<Step> {
    let s = String::from;
    let mut out = vec![
        Step::DropNulls { column: None },
        Step::DropNulls { column: Some(s("x")) },
        Step::DropNulls { column: Some(s("g")) },
        Step::FillNullMedian { column: None },
        Step::FillNullMedian { column: Some(s("x")) },
        Step::ZScore { column: s("x"), alias: s("") },
        Step::ZScore { column: s("same"), alias: s("z") },
        Step::GroupBy {
            keys: vec![s("g")],
            aggregates: [Reduce::Mean, Reduce::Median, Reduce::Sum, Reduce::Min, Reduce::Max, Reduce::Count]
                .map(|reduce| Aggregate { column: s("x"), reduce })
                .to_vec(),
        },
        Step::GroupBy { keys: vec![s("g"), s("ok")], aggregates: vec![] },
    ];
    for cmp in FilterCmp::ALL {
        for (column, value) in [("x", "2"), ("x", "words"), ("n", "3"), ("g", "b"), ("ok", "true")] {
            out.push(Step::Filter { column: s(column), cmp, value: s(value) });
        }
    }
    for column in ["x", "g", "n"] {
        for descending in [false, true] {
            out.push(Step::Sort { column: s(column), descending });
        }
    }
    for arith in ArithOp::ALL {
        out.push(Step::Mutate { name: s(" ratio "), left: s("x"), arith, right: s("n") });
    }
    out
}

pub(crate) fn same(a: &Table, b: &Table, what: &str) {
    assert_eq!(a.names(), b.names(), "{what}");
    assert_eq!(a.height(), b.height(), "{what}");
    for n in a.names() {
        assert_eq!(a.meta(&n), b.meta(&n), "{what}: {n}");
        if a.is_numeric(&n) {
            for (x, y) in a.values(&n).unwrap().iter().zip(b.values(&n).unwrap()) {
                let close = match (x, y) {
                    (Some(x), Some(y)) => (x - y).abs() < 1e-12,
                    (x, y) => x.is_none() && y.is_none(),
                };
                assert!(close, "{what}: {n}: {x:?} and {y:?}");
            }
        } else {
            assert_eq!(a.text(&n).unwrap(), b.text(&n).unwrap(), "{what}: {n}");
        }
    }
}

/// Every engine this build has gives what Arrow gives, for every step.
#[test]
fn engines_agree() {
    let t = table();
    for step in steps() {
        let want = ArrowEngine.apply(&t, &step).unwrap();
        for e in engines() {
            let got = e.apply(&t, &step).unwrap_or_else(|why| panic!("{} on {step:?}: {why}", e.name()));
            same(&want, &got, &format!("{} on {step:?}", e.name()));
        }
    }
}

#[test]
fn steps_do_what_they_say() {
    let t = table();
    let run = |s: Step| t.apply(&s).unwrap();
    assert_eq!(run(Step::DropNulls { column: None }).values("n").unwrap(), [1.0, 3.0, 5.0, 6.0].map(Some));
    let filled = run(Step::FillNullMedian { column: Some("x".into()) });
    assert_eq!(filled.values("x").unwrap()[1], Some(2.0));
    assert_eq!(filled.meta("x").unit.as_deref(), Some("Hz"));
    let sorted = run(Step::Sort { column: "x".into(), descending: true });
    assert_eq!(sorted.values("x").unwrap(), [Some(4.0), Some(2.0), Some(2.0), Some(-1.0), None, None]);
    let ratio = run(Step::Mutate { name: "r".into(), left: "x".into(), arith: ArithOp::Div, right: "n".into() });
    assert_eq!(ratio.values("r").unwrap()[..2], [Some(2.0), None]);
    let by = run(Step::GroupBy {
        keys: vec!["g".into()],
        aggregates: vec![Aggregate { column: "x".into(), reduce: Reduce::Mean }],
    });
    assert_eq!(by.labels("g").unwrap(), ["b", "a", "", "c"]);
    assert_eq!(by.values("x_mean").unwrap(), [Some(0.5), Some(4.0), None, Some(2.0)]);
    for bad in [
        Step::Sort { column: "nope".into(), descending: false },
        Step::ZScore { column: "g".into(), alias: String::new() },
    ] {
        for e in engines() {
            assert!(e.apply(&t, &bad).is_err(), "{}", e.name());
        }
    }
    let json = serde_json::to_string(&Step::DropNulls { column: None }).unwrap();
    assert_eq!(json, r#"{"op":"drop_nulls","column":null}"#);
}
