//! `kitchen-panels`: makes and checks the panels of a neuro-kitchen app.

#[cfg(not(target_family = "wasm"))]
fn main() -> std::process::ExitCode {
    tool::main()
}

#[cfg(target_family = "wasm")]
fn main() {}

#[cfg(not(target_family = "wasm"))]
mod tool {
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;
    use std::rc::Rc;

    use gpui_kit::{App, AppContext as _, Context, IntoElement, Render, Styled as _, Window, WindowOptions, div};
    use kitchen_panels::{
        MANIFEST, Manifest, Problem, check, draw_once, methods_from_json, new_panel, write_editor_files,
    };

    const USAGE: &str = "\
kitchen-panels: panels written as scripts for a neuro-kitchen app

  kitchen-panels new <name> [--in <folder>]       a panel that works, to change
  kitchen-panels check <folder>... [--methods <file>] [--no-draw]
                                                  what is wrong with a panel (or a folder of them)
  kitchen-panels types <folder>...                what an editor needs to complete and check main.js
  kitchen-panels schema                           the JSON Schema of panel.json

--methods: the app's calls as JSON (the answer of its call `methods`), to find those it does not have.
check answers 0 when nothing is wrong, 1 when something is, 2 when it was asked wrongly.";

    fn asked_wrongly(why: &str) -> ExitCode {
        eprintln!("{why}\n\n{USAGE}");
        ExitCode::from(2)
    }

    fn failed(problems: &[Problem]) -> ExitCode {
        for problem in problems {
            eprintln!("{problem}");
        }
        if problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) }
    }

    pub fn main() -> ExitCode {
        let mut args = std::env::args().skip(1);
        let command = args.next().unwrap_or_default();
        let (mut named, mut into, mut methods, mut draw) = (Vec::new(), PathBuf::from("."), None, true);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--no-draw" => draw = false,
                "--in" | "--methods" => {
                    let Some(value) = args.next() else { return asked_wrongly(&format!("{arg} takes a path")) };
                    if arg == "--in" { into = value.into() } else { methods = Some(value) }
                }
                _ if arg.starts_with('-') => return asked_wrongly(&format!("no option {arg}")),
                _ => named.push(arg),
            }
        }
        let folders = || named.iter().map(PathBuf::from).collect::<Vec<_>>();
        match (command.as_str(), named.as_slice()) {
            ("new", [name]) => match new_panel(&into, name) {
                Ok(folder) => {
                    println!("{}\n\nIts guide: https://neuro-kitchen.github.io/kitchen/apps/panels/", folder.display());
                    ExitCode::SUCCESS
                }
                Err(problem) => failed(&[problem]),
            },
            ("check", [_, ..]) => {
                let methods =
                    match methods.map(|file| std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))) {
                        Some(read) => match read.and_then(|text| methods_from_json(&text)) {
                            Ok(methods) => Some(methods),
                            Err(e) => return asked_wrongly(&e),
                        },
                        None => None,
                    };
                check_all(&folders(), methods.as_ref(), draw)
            }
            ("types", [_, ..]) => {
                let folders = folders();
                with_app(move |_, cx| folders.iter().filter_map(|f| write_editor_files(f, cx).err()).collect())
            }
            ("schema", []) => {
                println!("{:#}", Manifest::schema());
                ExitCode::SUCCESS
            }
            ("help" | "--help" | "-h", _) => {
                println!("{USAGE}");
                ExitCode::SUCCESS
            }
            _ => asked_wrongly("what should be done?"),
        }
    }

    /// The panels in `folder`: itself, or those in it.
    fn panels(folder: &Path) -> Vec<PathBuf> {
        if folder.join(MANIFEST).is_file() {
            return vec![folder.into()];
        }
        let inside = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
        let mut found: Vec<PathBuf> = inside.filter(|p| p.join(MANIFEST).is_file()).collect();
        found.sort();
        // None: `check` says what a panel is
        if found.is_empty() { vec![folder.into()] } else { found }
    }

    fn check_all(folders: &[PathBuf], methods: Option<&BTreeSet<String>>, draw: bool) -> ExitCode {
        let mut problems = Vec::new();
        let mut to_draw = Vec::new();
        for folder in folders.iter().flat_map(|f| panels(f)) {
            let report = check(&folder, methods);
            // One that does not hold together only says so again when it is drawn
            if report.problems.is_empty() {
                to_draw.push(folder);
            }
            problems.extend(report.problems);
        }
        let read = failed(&problems);
        if !draw || to_draw.is_empty() {
            return read;
        }
        let drawn = with_app(move |window, cx| {
            to_draw.iter().filter_map(|folder| draw_once(folder, window, cx).err()).collect()
        });
        if problems.is_empty() { drawn } else { read }
    }

    struct Nothing;

    impl Render for Nothing {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    /// Runs `work` in an app without a display, in a window nobody sees; what it finds is said.
    fn with_app(work: impl FnOnce(&mut Window, &mut App) -> Vec<Problem> + 'static) -> ExitCode {
        let code = Rc::new(Cell::new(ExitCode::from(1)));
        let answer = code.clone();
        gpui_kit::platform::headless().run(move |cx: &mut App| {
            gpui_kit::init(cx);
            let options = WindowOptions { show: false, focus: false, ..Default::default() };
            let opening = gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Nothing));
            cx.spawn(async move |cx| {
                match opening.await {
                    Ok((window, _)) => match cx.update(|cx| window.update(cx, |_, window, cx| work(window, cx))) {
                        Ok(problems) => answer.set(failed(&problems)),
                        Err(e) => eprintln!("the window closed: {e}"),
                    },
                    Err(e) => eprintln!("no window to draw in: {e}"),
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        code.get()
    }
}
