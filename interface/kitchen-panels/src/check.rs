//! What is wrong with a panel, before the app is opened ([`check()`]): its `panel.json`, the calls
//! it lists and those it makes, the functions of `kitchen` it imports. The rest, the script's syntax
//! and its first drawing, needs the engine: [`draw_once`](crate::draw_once).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kitchen_client::{Answer, Caller, Reply, Request, Runtime, RuntimeError};
use serde_json::Value;

use crate::calls::{self, Named};
use crate::manifest::{MAIN, MANIFEST, Manifest, icon_named};
use crate::module;
use crate::problem::Problem;

/// A runtime that refuses everything, saying why: a panel is checked without its app, or shows
/// before a project is open.
pub(crate) struct NoApp(pub &'static str);

impl Runtime for NoApp {
    fn call(&self, _: &Caller, _: Request) -> Reply<Answer> {
        Err(RuntimeError::Unsupported(self.0.into()))
    }
}

/// What [`check()`] found.
#[derive(Clone, Debug)]
pub struct Report {
    /// The panel, when its `panel.json` could be read.
    pub manifest: Option<Manifest>,
    /// What is wrong; empty: nothing was found.
    pub problems: Vec<Problem>,
}

/// Reads the panel in `folder` and says what is wrong with it. `methods`: the calls the app has
/// ([`methods_from_json`]), to say which of those listed it does not; without them the app's own
/// calls are taken as they are.
pub fn check(folder: &Path, methods: Option<&BTreeSet<String>>) -> Report {
    let manifest = match Manifest::read(folder) {
        Ok(manifest) => manifest,
        Err(problem) => return Report { manifest: None, problems: vec![problem] },
    };
    let mut problems = Vec::new();
    of_manifest(folder, &manifest, methods, &mut problems);
    if !folder.join(MAIN).is_file() {
        let missing = Problem::new("there is no main.js").at(folder.join(MAIN), None);
        problems.push(missing.help("It exports the panel's view: `export default class … extends View`."));
    }
    for file in scripts(folder) {
        match std::fs::read_to_string(&file) {
            Ok(text) => of_script(&file, &text, &manifest, &mut problems),
            Err(e) => problems.push(Problem::new(format!("not read: {e}")).at(file, None)),
        }
    }
    Report { manifest: Some(manifest), problems }
}

/// The names of the calls an app has, from JSON: the answer of the call `methods`, a list of
/// methods, or a list of names.
///
/// # Errors
///
/// It is none of those.
pub fn methods_from_json(text: &str) -> Result<BTreeSet<String>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("the methods: {e}"))?;
    let list = value.get("methods").unwrap_or(&value).as_array().ok_or("the methods: not a list")?;
    list.iter()
        .map(|m| m.as_str().or_else(|| m["name"].as_str()).map(String::from))
        .collect::<Option<_>>()
        .ok_or_else(|| "the methods: one has no name".into())
}

fn of_manifest(folder: &Path, manifest: &Manifest, methods: Option<&BTreeSet<String>>, out: &mut Vec<Problem>) {
    let file = folder.join(MANIFEST);
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let line_of = |what: &str| {
        let quoted = format!("\"{what}\"");
        text.lines().position(|l| l.contains(&quoted)).and_then(|at| u32::try_from(at + 1).ok())
    };
    if icon_named(&manifest.icon).is_none() {
        out.push(
            Problem::new(format!("no app ships the icon {:?}", manifest.icon))
                .at(&file, line_of(&manifest.icon))
                .help("Name a Lucide icon kitchen-ui has: table, list-checks, activity, chart-column, gauge, tag."),
        );
    }
    for call in &manifest.calls {
        let why = match calls::named(call) {
            Named::Refused => calls::why_not(call),
            Named::App if methods.is_some_and(|m| !m.contains(call)) => {
                let near = methods.map(|m| near(call, m)).unwrap_or_default();
                format!("the app has no call {call:?}{near}")
            }
            Named::App if !call.contains('.') => {
                format!(
                    "no call {call:?}: the runtime has {}; an app's have a dot (`curation.units`)",
                    calls::CORE.join(", ")
                )
            }
            Named::Core | Named::App => continue,
        };
        out.push(Problem::new(why).at(&file, line_of(call)).help("Take it out of `calls`, or name the one it is."));
    }
}

/// The app's calls in the family of `call`, to choose from.
fn near(call: &str, methods: &BTreeSet<String>) -> String {
    let family = call.split('.').next().unwrap_or_default();
    let there: Vec<&str> = methods.iter().filter(|m| m.split('.').next() == Some(family)).map(String::as_str).collect();
    if there.is_empty() { String::new() } else { format!(" (it has {})", there.join(", ")) }
}

/// The panel's scripts, in its folders too.
fn scripts(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut left = vec![folder.to_path_buf()];
    while let Some(dir) = left.pop() {
        for path in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
            let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.') || n == "node_modules");
            if hidden || path.is_symlink() {
                continue;
            }
            if path.is_dir() {
                left.push(path);
            } else if path.extension().is_some_and(|e| e == "js" || e == "mjs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn of_script(file: &Path, text: &str, manifest: &Manifest, out: &mut Vec<Problem>) {
    let code = without_comments(text);
    let line = |at: usize| u32::try_from(code[..at].matches('\n').count() + 1).ok();
    let listed = |call: &str| manifest.calls.iter().any(|c| c == call);
    let mut say = |at: usize, what: String, help: String| out.push(Problem::new(what).at(file, line(at)).help(help));
    let imported = imports(&code);
    for (name, (_, at)) in &imported.names {
        if name != "default" && !module::declared().contains(&name.as_str()) {
            say(*at, format!("`kitchen` has no {name}"), format!("It has {}.", module::declared().join(", ")));
        }
    }
    // The document functions: imported by name, or used through the whole module
    for function in module::declared() {
        let Some(call) = module::call_of(function).filter(|call| !listed(call)) else { continue };
        let at = imported.names.get(function).map(|(_, at)| *at).or_else(|| {
            let whole = imported.whole.as_ref()?;
            uses(&code, &format!("{whole}.{function}")).first().copied()
        });
        if let Some(at) = at {
            say(at, format!("{function} makes the call {call:?}, which panel.json does not list"), add(call));
        }
    }
    let local = |function: &str| {
        let named = imported.names.get(function).map(|(local, _)| local.clone());
        named.or_else(|| imported.whole.as_ref().map(|whole| format!("{whole}.{function}")))
    };
    for at in local("ask").map(|name| uses(&code, &name)).unwrap_or_default() {
        // A name made while it runs is refused then, by name
        let Some(call) = literal(&code[at..]) else { continue };
        match calls::named(call) {
            Named::Refused => say(at, calls::why_not(call), "There is no other way to it from a panel.".into()),
            _ if !listed(call) => say(at, format!("the call {call:?} is not listed in panel.json"), add(call)),
            _ => {}
        }
    }
    for at in local("watch").map(|name| uses(&code, &name)).unwrap_or_default() {
        let asked = parentheses(&code[at..]);
        let of_runtime = ["docs", "all_docs", "runs"].iter().any(|k| !words(asked, k).is_empty());
        if of_runtime && !listed("subscribe") {
            say(at, "watching documents or runs makes the call \"subscribe\"".into(), add("subscribe"));
        }
    }
}

fn add(call: &str) -> String {
    format!("Add {call:?} to `calls` in panel.json.")
}

/// What a script imports of `kitchen`.
#[derive(Default)]
struct Imports {
    /// Per name of the module, its name in the script, and where.
    names: BTreeMap<String, (String, usize)>,
    /// The whole module's name (`import * as kitchen`).
    whole: Option<String>,
}

fn imports(code: &str) -> Imports {
    let mut found = Imports::default();
    for at in words(code, "import") {
        let rest = &code[at + "import".len()..];
        // `from "…"`, before any other statement
        let Some(from) = words(rest, "from").first().copied() else { continue };
        let what = &rest[..from];
        if what.contains(';') || quoted(rest[from + "from".len()..].trim_start()) != Some(module::MODULE) {
            continue;
        }
        if let Some((_, whole)) = what.split_once("* as ") {
            found.whole = Some(whole.trim().to_string());
        }
        let (Some(open), Some(close)) = (what.find('{'), what.find('}')) else { continue };
        let mut start = open + 1;
        for part in what[start..close].split(',') {
            let place = at + "import".len() + start + (part.len() - part.trim_start().len());
            start += part.len() + 1;
            let (name, local) = part.split_once(" as ").unwrap_or((part, part));
            if !name.trim().is_empty() {
                found.names.insert(name.trim().to_string(), (local.trim().to_string(), place));
            }
        }
    }
    found
}

fn in_a_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Where `word` is, as a word of its own.
fn words(code: &str, word: &str) -> Vec<usize> {
    let alone = |at: usize| {
        let before = code[..at].chars().next_back();
        let after = code[at + word.len()..].chars().next();
        !before.is_some_and(|c| in_a_name(c) || c == '.') && !after.is_some_and(in_a_name)
    };
    code.match_indices(word).map(|(at, _)| at).filter(|at| alone(*at)).collect()
}

/// Where the function `name` is called.
fn uses(code: &str, name: &str) -> Vec<usize> {
    let mut at = words(code, name);
    at.retain(|at| code[at + name.len()..].trim_start().starts_with('('));
    at
}

/// The text the first argument of the call at the start of `code` is, when it is written there.
fn literal(code: &str) -> Option<&str> {
    quoted(code[code.find('(')? + 1..].trim_start())
}

/// The text in quotes at the start of `code`.
fn quoted(code: &str) -> Option<&str> {
    let quote = code.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let text = &code[1..];
    let text = &text[..text.find(quote)?];
    (!text.contains("${")).then_some(text)
}

/// What is in the first parentheses of `code`.
fn parentheses(code: &str) -> &str {
    let Some(open) = code.find('(') else { return "" };
    let mut depth = 0_usize;
    for (at, c) in code[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &code[open + 1..open + at];
        }
    }
    &code[open + 1..]
}

/// `text` with its comments blank, each line where it was. Quotes in a regular expression are taken
/// as a text's until the end of the line.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(_), '\\') => {
                out.push(c);
                out.extend(chars.next());
            }
            (Some(q), _) => {
                out.push(c);
                if c == q || (c == '\n' && q != '`') {
                    quote = None;
                }
            }
            (None, '"' | '\'' | '`') => {
                quote = Some(c);
                out.push(c);
            }
            (None, '/') if chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
            (None, '/') if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push(c);
                    }
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(calls: &[&str]) -> Manifest {
        let calls: Vec<String> = calls.iter().map(|c| (*c).to_string()).collect();
        serde_json::from_value(serde_json::json!({ "id": "a", "title": "A", "calls": calls })).unwrap()
    }

    fn found(script: &str, calls: &[&str]) -> Vec<(u32, String)> {
        let mut problems = Vec::new();
        of_script(Path::new("main.js"), script, &manifest(calls), &mut problems);
        problems.into_iter().map(|p| (p.line.unwrap(), p.message)).collect()
    }

    #[test]
    fn a_call_not_listed_is_found_where_it_is_made() {
        let script = "import { ask, save } from \"kitchen\";\n// ask(\"in.a.comment\")\nawait ask('list.count', {});\nthis.ask(\"x.y\");\nask(name);";
        let f = found(script, &["doc.save"]);
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(f[0].0 == 3 && f[0].1.contains("list.count"), "{f:?}");
        assert!(found(script, &["doc.save", "list.count"]).is_empty());
        let f = found(script, &["list.count"]);
        assert!(f[0].0 == 1 && f[0].1.contains("doc.save"), "{f:?}");
    }

    #[test]
    fn a_function_kitchen_does_not_have_is_named() {
        let f = found("import { View } from \"gpui-kit\";\nimport {\n  ask,\n  fetch,\n} from \"kitchen\";", &[]);
        assert_eq!(f, [(4, "`kitchen` has no fetch".to_string())]);
    }

    #[test]
    fn the_whole_module_is_followed_by_its_name() {
        let script = "import * as k from 'kitchen';\nk.ask(\"a.b\");\nk.undo(doc);\nk.watch({ values: [\"units\"] });\nk.watch({ docs: [f(1)] });";
        let f = found(script, &[]);
        assert_eq!(f.iter().map(|(line, _)| *line).collect::<BTreeSet<_>>(), BTreeSet::from([2, 3, 5]), "{f:?}");
    }

    #[test]
    fn the_calls_of_an_app_come_from_what_it_answers() {
        let names = BTreeSet::from(["a.b".to_string(), "c".to_string()]);
        assert_eq!(methods_from_json(r#"{ "methods": [{ "name": "a.b" }, "c"], "docs": [] }"#).unwrap(), names);
        assert!(methods_from_json("{}").is_err());
    }
}
