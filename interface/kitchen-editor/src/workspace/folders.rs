//! Folders in the scripts tree, as Zed's project panel: New folder and New script in a folder,
//! rename (the name typed in place), move by dragging onto a folder, remove an empty folder.

use super::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};

/// What the name typed in the tree makes.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum NameEdit {
    NewFolder(PathBuf),
    NewScript(PathBuf, CodeLanguage),
    Rename(PathBuf),
}

/// A script or folder being dragged in the tree.
#[derive(Clone)]
pub(super) struct Dragged {
    pub path: PathBuf,
    pub name: String,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(theme::SM))
            .py(px(2.))
            .rounded(px(theme::RADIUS_SM))
            .bg(color::raised())
            .border_1()
            .border_color(color::border())
            .text_sm()
            .text_color(color::text())
            .child(self.name.clone())
    }
}

/// A name for a file or folder: one part, no separators.
fn valid(name: &str) -> Result<&str, String> {
    let n = name.trim();
    if n.is_empty() || n == "." || n == ".." || n.contains(['/', '\\']) {
        return Err(format!("“{n}” is not a name"));
    }
    Ok(n)
}

impl CodeWorkspace {
    /// Starts typing a name in the tree for `edit`.
    pub(super) fn start_name_edit(&mut self, edit: NameEdit, window: &mut Window, cx: &mut Context<Self>) {
        let initial = match &edit {
            NameEdit::Rename(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            NameEdit::NewFolder(_) => "folder".into(),
            NameEdit::NewScript(_, l) => format!("script.{}", if *l == CodeLanguage::Rust { "rs" } else { "py" }),
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        input.update(cx, |i, cx| i.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |w, _, e: &InputEvent, window, cx| match e {
            InputEvent::PressEnter { .. } => w.finish_name_edit(window, cx),
            InputEvent::Blur => {
                w.name_edit = None;
                cx.notify();
            }
            _ => {}
        });
        self.name_edit = Some((edit, input, sub));
        cx.notify();
    }

    fn finish_name_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((edit, input, _)) = self.name_edit.take() else { return };
        let typed = input.read(cx).value().to_string();
        let done = valid(&typed).map(str::to_string).and_then(|name| match edit {
            NameEdit::NewFolder(parent) => {
                let dir = parent.join(&name);
                if self.store.exists(&dir) {
                    return Err(format!("{name} is there already"));
                }
                self.store.create_dir(&dir);
                self.folded.remove(&parent);
                Ok(())
            }
            NameEdit::NewScript(parent, language) => {
                let ext = if language == CodeLanguage::Rust { "rs" } else { "py" };
                let file = if name.contains('.') { name } else { format!("{name}.{ext}") };
                self.folded.remove(&parent);
                self.new_script_at(parent.join(file), language, window, cx).map(drop)
            }
            NameEdit::Rename(path) => {
                let to = path.with_file_name(&name);
                self.move_path(&path, &to, cx)
            }
        });
        if let Err(e) = done {
            self.message = Some((true, e));
        }
        self.rescan(cx);
        cx.notify();
    }

    /// Moves `from` (a script or folder) into `folder`.
    pub(super) fn move_into(&mut self, from: &Path, folder: &Path, cx: &mut Context<Self>) {
        if from.parent() == Some(folder) || folder.starts_with(from) {
            return;
        }
        let Some(name) = from.file_name() else { return };
        if let Err(e) = self.move_path(from, &folder.join(name), cx) {
            self.message = Some((true, e));
        }
        self.rescan(cx);
    }

    /// Renames or moves `from` to `to`; the open script follows (saved first).
    fn move_path(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        let open = self.selected().map(|s| s.path.clone()).filter(|p| p.starts_with(from));
        if open.is_some() && self.dirty {
            self.save(cx)?;
        }
        self.store.rename(from, to)?;
        if let Some(p) = open {
            let new = to.join(p.strip_prefix(from).unwrap_or(&p));
            let new = if p == from { to.to_path_buf() } else { new };
            self.rescan(cx);
            self.selected = self.scripts.iter().position(|s| s.path == new);
        }
        Ok(())
    }

    /// Removes the empty folder `dir`.
    pub(super) fn remove_folder(&mut self, dir: &Path, cx: &mut Context<Self>) {
        if let Err(e) = self.store.remove_dir(dir) {
            self.message = Some((true, e));
        }
        self.rescan(cx);
    }

    /// The row where a name is typed, when one is.
    pub(super) fn name_edit_row(&self) -> Option<gpui_kit::AnyElement> {
        let (edit, input, _) = self.name_edit.as_ref()?;
        let what = match edit {
            NameEdit::NewFolder(_) => "New folder",
            NameEdit::NewScript(..) => "New script",
            NameEdit::Rename(_) => "Rename",
        };
        Some(
            v_flex()
                .gap(px(2.))
                .px(px(theme::XS))
                .py(px(theme::XS))
                .child(div().text_xs().text_color(color::text_muted()).child(format!("{what} (Enter)")))
                .child(Input::new(input).small())
                .into_any_element(),
        )
    }

    /// The right-click menu of a folder row (`dir`; the scripts folder itself when `root`).
    pub(super) fn folder_menu(me: gpui_kit::WeakEntity<Self>, dir: PathBuf, root: bool, m: PopupMenu) -> PopupMenu {
        let item = |label: &'static str, edit: NameEdit| {
            let me = me.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = me.update(cx, |w, cx| w.start_name_edit(edit.clone(), window, cx));
            })
        };
        let m = m
            .item(item("New .py here", NameEdit::NewScript(dir.clone(), CodeLanguage::Python)))
            .item(item("New .rs here", NameEdit::NewScript(dir.clone(), CodeLanguage::Rust)))
            .item(item("New folder", NameEdit::NewFolder(dir.clone())));
        if root {
            return m;
        }
        let me2 = me.clone();
        let d = dir.clone();
        m.separator()
            .item(item("Rename", NameEdit::Rename(dir)))
            .item(PopupMenuItem::new("Remove (when empty)").on_click(move |_, _, cx| {
                let _ = me2.update(cx, |w, cx| w.remove_folder(&d, cx));
            }))
    }

    /// The right-click menu of a script row.
    pub(super) fn script_menu(me: gpui_kit::WeakEntity<Self>, path: PathBuf, m: PopupMenu) -> PopupMenu {
        let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let edit = |label: &'static str, e: NameEdit| {
            let me = me.clone();
            PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = me.update(cx, |w, cx| w.start_name_edit(e.clone(), window, cx));
            })
        };
        m.item(edit("Rename", NameEdit::Rename(path)))
            .separator()
            .item(edit("New .py beside it", NameEdit::NewScript(parent.clone(), CodeLanguage::Python)))
            .item(edit("New folder beside it", NameEdit::NewFolder(parent)))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_one_part() {
        assert_eq!(super::valid(" a.py ").unwrap(), "a.py");
        assert!(super::valid("a/b").is_err());
        assert!(super::valid("..").is_err());
        assert!(super::valid("  ").is_err());
    }
}
