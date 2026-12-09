//! Python's part of reading a script's interface: the function decorated with the app's `op`
//! decorators, and a `def`'s signature. The rules after reading are the crate's
//! (`interface.rs`). (Moved unchanged from `interface.rs`, plan 66.)

use crate::interface::{Options, RawArg, RawSignature, balanced, decl, split_top};

/// The first function decorated with one of the app's `op` decorators.
pub(crate) fn read_decorated(text: &str, opts: &Options) -> Option<RawSignature> {
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].trim_start().starts_with('@') {
            i += 1;
            continue;
        }
        // The decorator block: from here to the `def`, joining lines inside brackets
        let mut decorators: Vec<String> = Vec::new();
        let mut j = i;
        while j < lines.len() && lines[j].trim_start().starts_with('@') {
            let mut d = lines[j].trim().to_string();
            while balanced_or_bare(&d).is_none() && j + 1 < lines.len() {
                j += 1;
                d.push(' ');
                d.push_str(lines[j].trim());
            }
            decorators.push(d);
            j += 1;
        }
        let rest = lines[j.min(lines.len())..].join("\n");
        let mut raw = RawSignature::default();
        let mut is_op = false;
        for d in &decorators {
            let body = &d[1..];
            let Some((alias, call)) = body.split_once('.') else { continue };
            if !opts.aliases.iter().any(|a| a == alias.trim()) {
                continue;
            }
            let (name, args) = match call.find('(') {
                Some(p) => (&call[..p], balanced(&call[p..]).map(|(inside, _)| inside).unwrap_or("")),
                None => (call.trim(), ""),
            };
            match name.trim() {
                "op" | "transform" | "operation" => {
                    is_op = true;
                    raw.op = Some(decl(args, &[]));
                }
                "param" => raw.params.push(decl(args, &["name", "default"])),
                "input" => raw.inputs.push(decl(args, &["name", "type"])),
                "output" => raw.outputs.push(decl(args, &["name", "type"])),
                _ => {}
            }
        }
        if is_op && let Some(def) = read_def_at(&rest) {
            return Some(RawSignature {
                function: def.function,
                args: def.args,
                returns: def.returns,
                doc: def.doc,
                ..raw
            });
        }
        i = j.max(i + 1);
    }
    None
}

fn balanced_or_bare(d: &str) -> Option<()> {
    match d.find('(') {
        Some(p) => balanced(&d[p..]).map(|_| ()),
        None => Some(()),
    }
}

/// The function `name`'s signature, wherever it is defined at the top level.
pub(crate) fn read_def(text: &str, name: &str) -> Option<RawSignature> {
    let at = text.lines().position(|l| l.starts_with(&format!("def {name}(")))?;
    read_def_at(&text.lines().skip(at).collect::<Vec<_>>().join("\n"))
}

/// The signature of the `def` that `text` starts with (after blank lines).
fn read_def_at(text: &str) -> Option<RawSignature> {
    let t = text.trim_start();
    let t = t.strip_prefix("async ").unwrap_or(t);
    let after = t.strip_prefix("def ")?;
    let p = after.find('(')?;
    let function = after[..p].trim().to_string();
    let (args_text, rest) = balanced(&after[p..])?;
    let colon = rest.find(':')?;
    let returns = rest[..colon].trim().strip_prefix("->").map(|r| r.trim().to_string());
    let mut args = Vec::new();
    for a in split_top(args_text, ',') {
        let a = a.trim();
        if a.is_empty() || a == "/" || a == "*" || a.starts_with('*') {
            continue;
        }
        let (lhs, default) = match split_top(a, '=').as_slice() {
            [l, d] => (l.clone(), Some(d.trim().to_string())),
            _ => (a.to_string(), None),
        };
        let (name, annotation) = match lhs.split_once(':') {
            Some((n, t)) => (n.trim().to_string(), Some(t.trim().to_string())),
            None => (lhs.trim().to_string(), None),
        };
        args.push(RawArg { name, annotation, default });
    }
    // The docstring: the first statement, if a string
    let body = rest[colon + 1..].trim_start();
    let doc = ["\"\"\"", "'''"].iter().find_map(|q| {
        let inner = body.strip_prefix(q)?;
        let end = inner.find(q)?;
        inner[..end].trim().lines().next().map(|l| l.trim().to_string())
    });
    Some(RawSignature { function, args, returns, doc, ..Default::default() })
}

