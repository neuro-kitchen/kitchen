//! The scripts tree: folders, files and their git marks.

use super::folders::Dragged;
use super::*;

/// The git state of every changed file under `dir` (none when it is not in a repository).
pub(super) fn git_marks(dir: &std::path::Path) -> std::collections::HashMap<PathBuf, GitMark> {
    let mut out = std::collections::HashMap::new();
    let git = |args: &[&str]| {
        std::process::Command::new("git").arg("-C").arg(dir).args(args).output().ok().filter(|o| o.status.success())
    };
    let Some(root) = git(&["rev-parse", "--show-toplevel"]) else { return out };
    let root = PathBuf::from(String::from_utf8_lossy(&root.stdout).trim());
    let Some(st) = git(&["status", "--porcelain=v1", "--untracked-files=all", "--", "."]) else { return out };
    for line in String::from_utf8_lossy(&st.stdout).lines() {
        if line.len() < 4 {
            continue;
        }
        let (code, path) = line.split_at(3);
        let mark = if code.starts_with("??") || code.starts_with('A') { GitMark::New } else { GitMark::Modified };
        let path = path.rsplit(" -> ").next().unwrap_or(path).trim_matches('"');
        out.insert(root.join(path), mark);
    }
    out
}

/// A row of the scripts tree.
enum TreeRow {
    Folder { path: PathBuf, name: String, depth: usize, folded: bool },
    File { index: usize, depth: usize },
}

impl CodeWorkspace {
    /// The scripts folder as rows: folders first, then files, each folder's rows under it unless
    /// it is folded.
    fn tree_rows(&self) -> Vec<TreeRow> {
        use std::collections::BTreeMap;
        #[derive(Default)]
        struct Dir {
            dirs: BTreeMap<String, Dir>,
            files: Vec<usize>,
        }
        let mut root = Dir::default();
        // Every folder, an empty one too
        for f in &self.folders {
            let Ok(rel) = f.strip_prefix(&self.dir) else { continue };
            let mut d = &mut root;
            for c in rel.components() {
                d = d.dirs.entry(c.as_os_str().to_string_lossy().into_owned()).or_default();
            }
        }
        for (i, s) in self.scripts.iter().enumerate() {
            let rel = s.path.strip_prefix(&self.dir).unwrap_or(&s.path);
            let parts: Vec<String> = rel
                .parent()
                .map(|p| p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect())
                .unwrap_or_default();
            let mut d = &mut root;
            for p in parts {
                d = d.dirs.entry(p).or_default();
            }
            d.files.push(i);
        }
        fn walk(
            d: &Dir,
            at: &std::path::Path,
            depth: usize,
            folded: &std::collections::BTreeSet<PathBuf>,
            scripts: &[Script],
            out: &mut Vec<TreeRow>,
        ) {
            for (name, sub) in &d.dirs {
                let path = at.join(name);
                let f = folded.contains(&path);
                out.push(TreeRow::Folder { path: path.clone(), name: name.clone(), depth, folded: f });
                if !f {
                    walk(sub, &path, depth + 1, folded, scripts, out);
                }
            }
            let mut files = d.files.clone();
            files.sort_by_key(|&i| scripts[i].name().to_lowercase());
            out.extend(files.into_iter().map(|index| TreeRow::File { index, depth }));
        }
        let mut out = Vec::new();
        walk(&root, &self.dir, 1, &self.folded, &self.scripts, &mut out);
        out
    }

    /// The scripts pane (Zed's project panel): the folder as a tree, folders fold, each file with
    /// its language's icon and what it is; it sits left or right of the editor and resizes.
    pub(super) fn files_pane(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const INDENT: f32 = 14.;
        let root_name = self
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.dir.display().to_string());
        let root_folded = self.folded.contains(&self.dir);
        let lang_color = |l: CodeLanguage| if l == CodeLanguage::Rust { theme::data(5) } else { theme::data(4) };
        let guide = |depth: usize| {
            h_flex().flex_none().h_full().children((1..depth).map(|_| {
                div().flex_none().w(px(INDENT)).h_full().border_l_1().border_color(color::border().opacity(0.6))
            }))
        };
        let mut rows: Vec<gpui_kit::AnyElement> = self.document_rows(cx);
        rows.extend(self.name_edit_row());
        let dir = self.dir.clone();
        let (menu_me, menu_dir, drop_dir) = (cx.entity().downgrade(), self.dir.clone(), self.dir.clone());
        rows.push(
            h_flex()
                .id("code-tree-root")
                .drag_over::<Dragged>(|d, _, _, _| d.bg(color::selection()))
                .on_drop(cx.listener(move |w, d: &Dragged, _, cx| w.move_into(&d.path, &drop_dir, cx)))
                .h(px(24.))
                .px(px(theme::XS))
                .gap(px(theme::XS))
                .items_center()
                .rounded(px(theme::RADIUS_SM))
                .hover(|d| d.bg(color::hover()))
                .cursor_pointer()
                .on_click(cx.listener(move |w, _, _, cx| {
                    if !w.folded.remove(&dir) {
                        w.folded.insert(dir.clone());
                    }
                    cx.notify();
                }))
                .child(
                    Icon::new(if root_folded { IconName::ChevronRight } else { IconName::ChevronDown })
                        .xsmall()
                        .text_color(color::text_muted()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::text())
                        .child(root_name),
                )
                .context_menu(move |m: PopupMenu, _, _| Self::folder_menu(menu_me.clone(), menu_dir.clone(), true, m))
                .into_any_element(),
        );
        if !root_folded {
            for row in self.tree_rows() {
                match row {
                    TreeRow::Folder { path, name, depth, folded } => {
                        let p = path.clone();
                        let (me, menu_path, drop_path) = (cx.entity().downgrade(), path.clone(), path.clone());
                        let dragged = Dragged { path: path.clone(), name: name.clone() };
                        rows.push(
                            h_flex()
                                .id(SharedString::from(format!("code-tree-dir-{}", path.display())))
                                .on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                                .drag_over::<Dragged>(|d, _, _, _| d.bg(color::selection()))
                                .on_drop(cx.listener(move |w, d: &Dragged, _, cx| w.move_into(&d.path, &drop_path, cx)))
                                .h(px(24.))
                                .pr(px(theme::XS))
                                .items_center()
                                .rounded(px(theme::RADIUS_SM))
                                .hover(|d| d.bg(color::hover()))
                                .cursor_pointer()
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    if !w.folded.remove(&p) {
                                        w.folded.insert(p.clone());
                                    }
                                    cx.notify();
                                }))
                                .child(div().flex_none().w(px(theme::XS)))
                                .child(guide(depth))
                                .child(
                                    Icon::new(if folded { IconName::ChevronRight } else { IconName::ChevronDown })
                                        .xsmall()
                                        .text_color(color::text_muted()),
                                )
                                .child(
                                    Icon::new(if folded { IconName::Folder } else { IconName::FolderOpen })
                                        .small()
                                        .text_color(color::text_muted()),
                                )
                                .child(
                                    div()
                                        .ml(px(theme::XS))
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .text_color(color::text())
                                        .child(name),
                                )
                                .context_menu(move |m: PopupMenu, _, _| {
                                    Self::folder_menu(me.clone(), menu_path.clone(), false, m)
                                })
                                .into_any_element(),
                        );
                    }
                    TreeRow::File { index, depth } => {
                        let s = &self.scripts[index];
                        let kind = match (&s.meta.command, &s.meta.node) {
                            (Some(_), Some(_)) => "command · node",
                            (Some(_), None) => "command",
                            (None, Some(_)) => "node",
                            (None, None) => "",
                        };
                        let open = self.selected == Some(index);
                        let selected = open && self.document.is_none();
                        let file = s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        // Zed's colours: unsaved here, changed since the commit, new
                        let unsaved = open && self.dirty;
                        let mark = self.git.get(&s.path).copied();
                        let name_color = match mark {
                            Some(GitMark::Modified) => color::warning(),
                            Some(GitMark::New) => color::success(),
                            None => color::text(),
                        };
                        let badge = mark.map(|m| match m {
                            GitMark::Modified => ("M", color::warning()),
                            GitMark::New => ("U", color::success()),
                        });
                        let (me, menu_path) = (cx.entity().downgrade(), s.path.clone());
                        let dragged = Dragged { path: s.path.clone(), name: file.clone() };
                        rows.push(
                            h_flex()
                                .id(SharedString::from(format!("script-{}", s.name())))
                                .on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()))
                                .h(px(24.))
                                .pr(px(theme::SM))
                                .items_center()
                                .rounded(px(theme::RADIUS_SM))
                                .when(selected, |d| {
                                    d.bg(color::selection()).border_l_2().border_color(color::selection_edge())
                                })
                                .when(!selected, |d| d.hover(|d| d.bg(color::hover())))
                                .cursor_pointer()
                                .on_click(cx.listener(move |w, _, window, cx| w.select(index, window, cx)))
                                .child(div().flex_none().w(px(theme::XS)))
                                .child(guide(depth))
                                .child(div().flex_none().w(px(16.)))
                                .child(
                                    Icon::new(if s.language == CodeLanguage::Rust {
                                        IconName::FileCode
                                    } else {
                                        IconName::FileText
                                    })
                                    .small()
                                    .text_color(lang_color(s.language)),
                                )
                                .child(
                                    div()
                                        .ml(px(theme::XS))
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .text_color(name_color)
                                        .child(file),
                                )
                                .when(!kind.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .max_w(px(96.))
                                            .truncate()
                                            .text_xs()
                                            .text_color(color::text_muted())
                                            .child(kind),
                                    )
                                })
                                .when(unsaved, |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .ml(px(theme::XS))
                                            .size(px(7.))
                                            .rounded_full()
                                            .bg(color::accent_mark()),
                                    )
                                })
                                .children(badge.map(|(l, c)| {
                                    div()
                                        .flex_none()
                                        .ml(px(theme::XS))
                                        .w(px(12.))
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(c)
                                        .child(l)
                                }))
                                .context_menu(move |m: PopupMenu, _, _| {
                                    Self::script_menu(me.clone(), menu_path.clone(), m)
                                })
                                .into_any_element(),
                        );
                    }
                }
            }
        }
        if self.scripts.is_empty() {
            rows.push(
                div()
                    .px(px(theme::SM))
                    .py(px(theme::SM))
                    .text_xs()
                    .text_color(color::text_muted())
                    .child("No scripts yet: + makes one; right-click for a folder.")
                    .into_any_element(),
            );
        }
        let left = self.files_left;
        let edge = div()
            .absolute()
            .top_0()
            .bottom_0()
            .when(left, |d| d.right(px(-3.)))
            .when(!left, |d| d.left(px(-3.)))
            .w(px(6.))
            .cursor_col_resize()
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|w, e: &gpui_kit::MouseDownEvent, _, cx| {
                    w.files_drag = Some((e.position.x.as_f32(), w.files_w));
                    cx.stop_propagation();
                }),
            );
        let me = cx.entity().downgrade();
        v_flex()
            .id("code-scripts-pane")
            .relative()
            .flex_none()
            .w(px(self.files_w))
            // Right-click: where the pane sits, and the rest of its actions
            .context_menu(move |m: PopupMenu, _, _| {
                let (a, b, c) = (me.clone(), me.clone(), me.clone());
                m.item(PopupMenuItem::new(if left { "Move to the right" } else { "Move to the left" }).on_click(
                    move |_, _, cx| {
                        let _ = a.update(cx, |w, cx| {
                            w.files_left = !w.files_left;
                            cx.notify();
                        });
                    },
                ))
                .item(PopupMenuItem::new("Look for scripts again").on_click(move |_, _, cx| {
                    let _ = b.update(cx, |w, cx| w.rescan(cx));
                }))
                .separator()
                .item(PopupMenuItem::new("Hide the scripts").on_click(move |_, _, cx| {
                    let _ = c.update(cx, |w, cx| {
                        w.sidebar_open = false;
                        cx.notify();
                    });
                }))
            })
            .h_full()
            .rounded(px(theme::RADIUS_LG))
            .bg(color::panel())
            .child(
                h_flex()
                    .flex_none()
                    .h(px(34.))
                    .pl(px(theme::MD))
                    .pr(px(theme::XS))
                    .gap(px(2.))
                    .items_center()
                    .border_b_1()
                    .border_color(color::border())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color::text_muted())
                            .child(format!("SCRIPTS  {}", self.scripts.len())),
                    )
                    .child({
                        let me = cx.entity().downgrade();
                        Button::new("code-scripts-new")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Plus)
                            .tooltip("A new script")
                            .dropdown_menu(move |m: PopupMenu, _, _| {
                                let (py, rs) = (me.clone(), me.clone());
                                m.item(PopupMenuItem::new("Python script (.py)").on_click(move |_, window, cx| {
                                    let _ = py.update(cx, |w, cx| {
                                        if let Err(e) = w.new_script(CodeLanguage::Python, window, cx) {
                                            w.message = Some((true, e));
                                        }
                                    });
                                }))
                                .item(
                                    PopupMenuItem::new("Rust script (.rs)").on_click(move |_, window, cx| {
                                        let _ = rs.update(cx, |w, cx| {
                                            if let Err(e) = w.new_script(CodeLanguage::Rust, window, cx) {
                                                w.message = Some((true, e));
                                            }
                                        });
                                    }),
                                )
                            })
                    })
                    .child(
                        Button::new("code-scripts-new-folder")
                            .ghost()
                            .xsmall()
                            .icon(IconName::FolderOpen)
                            .tooltip("New folder (right-click a folder for more)")
                            .on_click(cx.listener(|w, _, window, cx| {
                                let dir = w.dir.clone();
                                w.start_name_edit(super::folders::NameEdit::NewFolder(dir), window, cx)
                            })),
                    )
                    .child(
                        Button::new("code-scripts-refresh")
                            .ghost()
                            .xsmall()
                            .icon(IconName::RotateCcw)
                            .tooltip("Look for scripts again")
                            .on_click(cx.listener(|w, _, _, cx| w.rescan(cx))),
                    ),
            )
            .child(
                v_flex()
                    .id("code-scripts")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(theme::XS))
                    .gap(px(1.))
                    .children(rows),
            )
            .child(edge)
    }
}
