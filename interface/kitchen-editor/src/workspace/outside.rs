//! The script outside this editor: the external editor, writes from outside (a conflict when it
//! was edited here too), and the change marks against a baseline.

use super::*;

impl CodeWorkspace {
    /// Opens the script in the external editor, saved first so it sees what is shown here; the
    /// workspace follows the file while it is edited there.
    pub fn open_external(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.not_a_document("open a script first")?;
        if !self.store.is_files() {
            return Err("Scripts here are not files: no external editor".into());
        }
        if self.dirty {
            self.save(cx)?;
        }
        let path = self.selected().map(|s| s.path.clone()).ok_or("no script open")?;
        let line = self.editor().and_then(|e| e.read(cx).error_list().first().map(|(l, _)| *l)).unwrap_or(1);
        let editor = self.external_editor();
        editor.open(&path, line)?;
        self.message = Some((false, format!("Opened in {}: changes there show here when saved", editor.name)));
        cx.notify();
        Ok(())
    }

    /// Written outside while edited here: the outside text.
    pub fn conflict(&self) -> Option<&str> {
        self.conflict.as_deref()
    }

    /// Settles a conflict: `theirs` takes the file's text, else the text here stays (and the
    /// next save writes it over the file).
    pub fn resolve_conflict(&mut self, theirs: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.conflict.take() else { return };
        if theirs {
            self.take_outside(text, window, cx);
        }
        cx.notify();
    }

    /// Looks at the open script for writes from outside: taken when nothing was edited here,
    /// else held as a conflict for the user to settle.
    pub(super) fn check_outside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(watched) = &mut self.watched else { return };
        match watched.check() {
            FileChange::Same => {}
            FileChange::Gone => {
                self.message = Some((true, format!("{} was deleted or moved outside", watched.path().display())));
                self.watched = None;
                self.rescan(cx);
            }
            FileChange::Changed(text) if self.dirty => {
                self.conflict = Some(text);
                cx.notify();
            }
            FileChange::Changed(text) => {
                self.take_outside(text, window, cx);
                self.message = Some((false, "Reloaded: changed in another editor".into()));
            }
        }
    }

    /// Shows `text`, read from the file, as the script's text (not edited here).
    pub(super) fn take_outside(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let path = self.selected().map(|s| s.path.clone());
        editor.update(cx, |e, cx| e.set_text(text.clone(), window, cx));
        self.dirty = false;
        if let Some(path) = path {
            if let Some(t) = &mut self.tracking {
                t.reloaded(&path, &text);
            }
            if let Some(w) = &mut self.watched {
                w.wrote(&text);
            }
        }
        self.rescan(cx);
        let problems = self.selected().map(|s| s.meta.problems.clone()).unwrap_or_default();
        editor.update(cx, |e, cx| e.set_errors(problems, cx));
        self.refresh_changes(cx);
        cx.notify();
    }

    /// Whether the change marks show.
    pub fn changes_shown(&self) -> bool {
        self.show_changes
    }

    /// What the change marks compare against.
    pub fn change_base(&self) -> ChangeBase {
        self.change_base
    }

    /// The open script's baselines.
    pub fn change_tracking(&self) -> Option<&ChangeTracking> {
        self.tracking.as_ref()
    }

    /// Shows or hides the change marks (the toolbar button and the `[code] toggle_changes` key).
    pub fn toggle_changes(&mut self, cx: &mut Context<Self>) {
        self.show_changes = !self.show_changes;
        self.refresh_changes(cx);
        cx.notify();
    }

    /// Compares the marks against `base` (shown at once); an error when it is the last commit and
    /// the script is not in a repository with one.
    pub fn set_change_base(&mut self, base: ChangeBase, cx: &mut Context<Self>) -> Result<(), String> {
        if let Some(t) = &mut self.tracking
            && !t.set_base(base)
        {
            return Err("This script is not in a git repository with a commit".into());
        }
        self.change_base = base;
        self.show_changes = true;
        self.refresh_changes(cx);
        cx.notify();
        Ok(())
    }

    /// Hands the marks to the editor (none while hidden).
    pub(super) fn refresh_changes(&mut self, cx: &mut Context<Self>) {
        let Some((editor, _)) = &self.editor else { return };
        let editor = editor.clone();
        let marks = match (&self.tracking, self.show_changes) {
            (Some(t), true) => t.marks(&editor.read(cx).text(cx)),
            _ => Vec::new(),
        };
        self.changes_text = self.show_changes.then(|| summary_text(&marks));
        editor.update(cx, |e, cx| e.set_changes(marks, cx));
    }
}
