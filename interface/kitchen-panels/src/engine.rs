//! The script engine, gpui-shell, and nothing of it outside: one runtime per app ([`start`]), a
//! panel's folder loaded as a view that has the module `kitchen` and no other power.

use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::{App, Entity, Global, Window};
use gpui_shell::{Capabilities, HostModule, ScriptView, ShellRuntime, policy};

use crate::manifest::{MAIN, Manifest};
use crate::module;
use crate::problem::Problem;
use crate::session::Session;
use crate::values::Values;

/// The engine's own manifest: it would fetch packages and grant powers.
const ENGINE_MANIFEST: &str = "gpui-shell.json";

/// Run once before any panel: `cx.open_url` calls this global without asking for a grant, and a
/// panel that opens addresses by itself could send out what it reads. Every panel shares the
/// globals, and this one cannot be set again. A link the user clicks still opens.
const NO_ADDRESSES: &str = r#"import { View, div } from "gpui-kit";
Object.defineProperty(globalThis, "__open_url", {
  value: () => { throw new Error("a panel does not open web addresses; show a link to click"); },
  writable: false,
  configurable: false,
});
export default class Locked extends View {
  render() { return div(); }
}
"#;

/// The app's script runtime. Views keep it too, and must go before it does.
struct Engine(Rc<ShellRuntime>);

impl Global for Engine {}

fn runtime(cx: &mut App) -> Result<Rc<ShellRuntime>, Problem> {
    if let Some(engine) = cx.try_global::<Engine>() {
        return Ok(engine.0.clone());
    }
    // `gpui_shell::init` is left out: all it adds to `gpui_kit::init` is the base's key bindings a
    // second time, over the app's
    let runtime = ShellRuntime::new(cx).map_err(|e| Problem::new(format!("the script engine did not start: {e:#}")))?;
    runtime.set_editor_files(false);
    lock(&runtime).map_err(|e| Problem::new(format!("the script engine was not locked: {e:#}")))?;
    cx.set_global(Engine(runtime.clone()));
    Ok(runtime)
}

/// Runs [`NO_ADDRESSES`] in `runtime`, which loads scripts only from a folder.
fn lock(runtime: &Rc<ShellRuntime>) -> Result<(), Box<dyn std::error::Error>> {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let at = std::time::UNIX_EPOCH.elapsed()?.as_nanos();
    let name = format!("kitchen-panels-lock-{}-{at}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
    let folder = std::env::temp_dir().join(name);
    // Not `create_dir_all`: a folder that is there already is someone else's
    std::fs::create_dir(&folder)?;
    let loaded = std::fs::write(folder.join(MAIN), NO_ADDRESSES)
        .map_err(Into::into)
        .and_then(|()| Ok(runtime.load_application(&folder.canonicalize()?, MAIN).map(drop)?));
    let _ = std::fs::remove_dir_all(&folder);
    loaded
}

/// Starts the script engine now, not with the first panel that shows. After `gpui_kit::init`.
///
/// # Errors
///
/// The engine does not start here.
pub fn start(cx: &mut App) -> Result<(), Problem> {
    runtime(cx).map(drop)
}

/// Runs `work` with scripts loaded in it holding `module` alone. Whatever is loaded after gets
/// nothing.
fn with_module<R>(id: &str, module: HostModule, work: impl FnOnce() -> Result<R, Problem>) -> Result<R, Problem> {
    let granted = policy::Policy::new()
        .with_application(id)
        .with_capabilities(Capabilities::new())
        .with_host_module(module)
        .map_err(|e| Problem::new(format!("the module `kitchen`: {e}")))?;
    policy::set_default(granted);
    let done = work();
    policy::set_default(policy::Policy::new());
    done
}

fn no_packages(folder: &Path) -> Result<(), Problem> {
    let file = folder.join(ENGINE_MANIFEST);
    if !file.exists() {
        return Ok(());
    }
    Err(Problem::new("a panel has no packages and no powers of its own")
        .at(file, None)
        .help("Delete this file: panel.json is all a panel needs."))
}

/// Loads the panel in `folder` (its whole path) and runs its `init`; it draws when it shows.
pub(crate) fn load(
    folder: &Path,
    id: &str,
    module: HostModule,
    window: &mut Window,
    cx: &mut App,
) -> Result<Entity<ScriptView>, Problem> {
    no_packages(folder)?;
    let runtime = runtime(cx)?;
    with_module(id, module, || {
        runtime
            .load_application(folder, MAIN)
            .and_then(|loaded| runtime.mount_application(&loaded, window, cx))
            .map_err(|e| Problem::of_script(folder, &format!("{e:#}")))
    })
}

/// Loads the panel in `folder` and draws it once in `window`, whose view it replaces. Its calls are
/// all refused and every shared value is null: a panel draws also before it has its data.
///
/// # Errors
///
/// What went wrong, with the script's file and line.
pub fn draw_once(folder: &Path, window: &mut Window, cx: &mut App) -> Result<(), Problem> {
    let manifest = Manifest::read(folder)?;
    let folder = folder.canonicalize().map_err(|e| Problem::new(e.to_string()).at(folder, None))?;
    no_packages(&folder)?;
    let runtime = runtime(cx)?;
    let session = Session::new(
        std::sync::Arc::new(crate::check::NoApp("there is no app while a panel is checked")),
        Values::of_any_name(),
        std::sync::Arc::new(|| "check".to_string()),
        &manifest.id,
        &manifest.calls,
    );
    let module = module::module(&session, Rc::new(|_, _| {}));
    with_module(&manifest.id, module, || {
        runtime.check(&folder, window, cx).map(drop).map_err(|e| Problem::of_script(&folder, &format!("{e:#}")))
    })
}

/// Writes what an editor needs to complete and check a panel's script into `folder`:
/// `gpui-kit.d.ts` (the elements and the module `kitchen`) and `jsconfig.json`. They are the
/// engine's to write again; keep them out of git.
///
/// # Errors
///
/// They cannot be written.
pub fn write_editor_files(folder: &Path, cx: &mut App) -> Result<(), Problem> {
    let runtime = runtime(cx)?;
    let session = Session::new(
        std::sync::Arc::new(crate::check::NoApp("there is no app while a panel is checked")),
        Values::of_any_name(),
        std::sync::Arc::new(|| "check".to_string()),
        "types",
        &[],
    );
    with_module("types", module::module(&session, Rc::new(|_, _| {})), || {
        runtime
            .write_type_declarations(folder)
            .map(drop)
            .map_err(|e| Problem::new(format!("not written: {e}")).at(folder, None))
    })
}
