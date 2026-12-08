//! A script file: its path, its language, its header.

use std::path::{Path, PathBuf};

use kitchen_ui::widgets::CodeLanguage;

use kitchen_scripts::Options;

use crate::header::{Port, ScriptMeta};
use crate::store::{FileStore, ScriptStore};

/// A script file.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    /// Its file.
    pub path: PathBuf,
    /// Python or Rust.
    pub language: CodeLanguage,
    /// What its header says.
    pub meta: ScriptMeta,
}

impl Script {
    /// The script at `path` (`.py` or `.rs`), its header read.
    pub fn load(path: &Path) -> Option<Script> {
        Script::read(path, &FileStore, None)
    }

    /// The script at `path` in `store`, its header read; with `ops`, a decorated operation
    /// (`@dspk.op`, kitchen-scripts' reading) is a pipeline node too when its header names none.
    pub fn read(path: &Path, store: &dyn ScriptStore, ops: Option<&Options>) -> Option<Script> {
        let language = Script::language_of(path)?;
        let text = store.read(path)?;
        Some(Script::from_text(path, language, &text, ops))
    }

    /// Python or Rust, from the file's extension (else not a script).
    pub fn language_of(path: &Path) -> Option<CodeLanguage> {
        // Type stubs (`lucem.pyi`) are for the language server, not scripts
        if path.extension().is_some_and(|e| e == "pyi") {
            return None;
        }
        let language = CodeLanguage::from_name(path.extension()?.to_str()?);
        matches!(language, CodeLanguage::Python | CodeLanguage::Rust).then_some(language)
    }

    /// The script `text` at `path`.
    pub fn from_text(path: &Path, language: CodeLanguage, text: &str, ops: Option<&Options>) -> Script {
        let mut meta = ScriptMeta::parse(text);
        if meta.node.is_none()
            && let Some(ops) = ops
            && let Some(i) = kitchen_scripts::Script::from_text(path, text, ops).interface
            && !i.outputs.is_empty()
        {
            let ports = |list: &[kitchen_contract::PortSpec]| {
                list.iter().map(|p| Port { name: p.name.clone(), ty: p.ty.0.clone() }).collect::<Vec<_>>()
            };
            meta.node = Some((ports(&i.inputs), ports(&i.outputs)));
            if meta.hint.is_none() && !i.summary.is_empty() {
                meta.hint = Some(i.summary.clone());
            }
        }
        Script { path: path.to_path_buf(), language, meta }
    }

    /// Its name (the file's stem).
    pub fn name(&self) -> String {
        self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// Its command id, when it is a command (`script.count_cells`).
    pub fn command_id(&self) -> Option<String> {
        self.meta.command.as_ref().map(|_| format!("script.{}", self.name()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decorated_operation_is_a_node_without_a_header_line() {
        let text = "import dspk\n\n@dspk.op(name=\"Detect spikes\")\n@dspk.output(\"events\", \"events\")\ndef detect(signal, threshold: float = 5.0) -> dict:\n    return {}\n";
        let ops = Options::new("dspk", &["signal", "events", "table"], "signal");
        let s = Script::from_text(Path::new("/s/detect.py"), CodeLanguage::Python, text, Some(&ops));
        let (inputs, outputs) = s.meta.node.expect("a node");
        assert_eq!(inputs, vec![Port { name: "signal".into(), ty: "signal".into() }]);
        assert_eq!(outputs, vec![Port { name: "events".into(), ty: "events".into() }]);
        // Without the app's options it is a plain script
        assert!(Script::from_text(Path::new("/s/detect.py"), CodeLanguage::Python, text, None).meta.node.is_none());
    }
}
