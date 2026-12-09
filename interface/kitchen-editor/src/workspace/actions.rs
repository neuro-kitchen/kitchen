//! What a script does: save (ruff formats, ty checks), run (a job with a cancel), as a pipeline
//! node, as a command.

use super::*;

impl CodeWorkspace {
    /// Writes the editor's text to the selected script, and reads its header again.
    pub fn save(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.not_a_document("nothing to save")?;
        let (Some(i), Some(editor)) = (self.selected, self.editor()) else { return Err("no script open".into()) };
        let mut text = editor.read(cx).text(cx);
        let path = self.scripts[i].path.clone();
        let python = cfg!(not(target_family = "wasm")) && self.scripts[i].language == CodeLanguage::Python;
        // ruff formats a Python script as it is saved (Settings › Python tools)
        if python
            && let Some(f) = crate::python_check::format(&path, &text)
            && f != text
        {
            text = f.clone();
            self.formatted = Some(f);
        }
        self.store.write(&path, &text)?;
        self.dirty = false;
        self.conflict = None;
        if let Some(w) = &mut self.watched {
            w.wrote(&text);
        }
        if let Some(t) = &mut self.tracking {
            t.saved(&path, &text);
        }
        self.refresh_changes(cx);
        self.rescan(cx);
        self.tool_problems.clear();
        let problems = self.selected().map(|s| s.meta.problems.clone()).unwrap_or_default();
        editor.update(cx, |e, cx| e.set_errors(problems, cx));
        self.message = Some((false, format!("Saved {}", path.display())));
        let uri = crate::lsp::uri(&path);
        for c in &self.attached {
            let _ = c.sync(&uri, &text).and_then(|_| c.saved(&uri));
        }
        // ruff's lint and ty's types, off the UI thread, then beside the header's problems
        if python {
            let (p, t) = (path.clone(), text.clone());
            cx.spawn(async move |this, cx| {
                let found = cx.background_spawn(async move { crate::python_check::problems(&p, &t) }).await;
                let _ = this.update(cx, |w, cx| {
                    if w.selected().map(|s| &s.path) != Some(&path) {
                        return;
                    }
                    w.tool_problems = found;
                    w.show_problems(cx);
                });
            })
            .detach();
        }
        Ok(())
    }

    /// Runs the selected script (saved first) with `args`, off the UI thread, as a job.
    pub fn run_selected(&mut self, args: Value, cx: &mut Context<Self>) -> Result<(), String> {
        self.not_a_document("open a script to run it")?;
        if self.dirty {
            self.save(cx)?;
        }
        let script = self.selected().cloned().ok_or("no script open")?;
        self.run(script, args, cx)
    }

    /// Runs `script` with `args`, off the UI thread, as a job; the output shows in the run panel.
    pub fn run(&mut self, script: Script, args: Value, cx: &mut Context<Self>) -> Result<(), String> {
        if self.running.is_some() {
            return Err("a script is running".into());
        }
        let job = jobs::start("script", &format!("Running {}", script.name()), false)?;
        self.running = Some(job.id);
        self.message = None;
        self.reveal = Some(layout::Part::Output);
        let input = json!({ "args": args, "context": (self.context)(cx) });
        let runner = self.runner.clone();
        let pending = self
            .async_runner
            .as_ref()
            .map(|r| r(&script, self.store.read(&script.path).unwrap_or_default(), input.clone()));
        let (s2, i2) = (script.clone(), input.clone());
        cx.spawn(async move |this, cx| {
            let out = match pending {
                Some(run) => run.await,
                None => cx.background_executor().spawn(async move { runner(&s2, &i2) }).await,
            };
            let cancelled = job.cancelled();
            drop(job);
            let _ = this.update(cx, |w, cx| {
                w.running = None;
                match out {
                    _ if cancelled => w.message = Some((true, "Stopped".into())),
                    Ok(output) => {
                        if let Some((editor, _)) = &w.editor
                            && w.selected().is_some_and(|s| s.path == script.path)
                        {
                            let errors = output.errors.clone();
                            editor.clone().update(cx, |e, cx| e.set_errors(errors, cx));
                        }
                        cx.emit(CodeEvent::Finished { script: script.path.clone(), input, output: output.clone() });
                        w.output = Some(output);
                    }
                    Err(e) => w.message = Some((true, e)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        Ok(())
    }

    /// The open script as a pipeline step, when it is one with port types this app has (else why
    /// not).
    pub fn selected_node(&self) -> Result<NodeSpec, String> {
        let s = self.selected().ok_or("no script open")?;
        let (nodes, bad) = self.nodes();
        nodes.into_iter().find(|n| n.script == s.path).ok_or_else(|| {
            bad.into_iter()
                .find(|b| b.starts_with(&format!("{}:", s.name())))
                .unwrap_or_else(|| "Not a pipeline step: add `kitchen: node = in …; out …` to its header".into())
        })
    }

    /// Asks the app to add the open script to its pipeline ([`CodeEvent::AddToPipeline`]), saved
    /// first so the step runs what is shown.
    pub fn add_to_pipeline(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.dirty {
            self.save(cx)?;
        }
        let node = self.selected_node()?;
        self.message = Some((false, format!("Added {} to the pipeline", node.title)));
        cx.emit(CodeEvent::AddToPipeline(node));
        cx.notify();
        Ok(())
    }

    /// The scripts that are pipeline nodes, checked against the app's port types (a node naming
    /// another type is left out, with the reason in the second list).
    pub fn nodes(&self) -> (Vec<NodeSpec>, Vec<String>) {
        let (mut ok, mut bad) = (Vec::new(), Vec::new());
        for s in &self.scripts {
            let Some((inputs, outputs)) = &s.meta.node else { continue };
            let unknown: Vec<&str> = inputs
                .iter()
                .chain(outputs)
                .map(|p| p.ty.as_str())
                .filter(|t| !self.port_types.iter().any(|k| k == t))
                .collect();
            if unknown.is_empty() {
                ok.push(NodeSpec {
                    id: format!("script.{}", s.name()),
                    title: s.meta.command.clone().unwrap_or_else(|| s.name()),
                    inputs: inputs.clone(),
                    outputs: outputs.clone(),
                    script: s.path.clone(),
                });
            } else {
                bad.push(format!(
                    "{}: unknown port type {} (this app has {})",
                    s.name(),
                    unknown.join(", "),
                    self.port_types.join(", ")
                ));
            }
        }
        (ok, bad)
    }

    /// Registers each command script in `registry` (its arguments the schema its header gives;
    /// running it starts it as a job and answers at once), replacing the ones registered before.
    pub fn register(&mut self, registry: &Registry, me: WeakEntity<Self>) {
        for id in self.registered.drain(..) {
            registry.remove(&id);
        }
        for s in &self.scripts {
            let (Some(id), Some(title)) = (s.command_id(), s.meta.command.clone()) else { continue };
            let (me1, script) = (me.clone(), s.clone());
            let mut c = CommandSpec::raw(
                id.clone(),
                title,
                if s.language == CodeLanguage::Rust { IconName::FileCode } else { IconName::FileText },
                s.meta.args.clone(),
                Rc::new(move |args, _, cx| {
                    let started = id_of(&script);
                    let script = script.clone();
                    me1.update(cx, |w, cx| w.run(script, args, cx)).map_err(|e| e.to_string())??;
                    Ok(json!({ "started": started }))
                }),
            )
            .group("Scripts")
            .hint(s.meta.hint.clone().unwrap_or_else(|| format!("Runs {}", s.path.display())));
            let me2 = me.clone();
            c = c.enabled(move |cx| match me2.upgrade().map(|w| w.read(cx).is_running()) {
                Some(false) => Ok(()),
                Some(true) => Err("A script is running".into()),
                None => Err("The Code workspace is closed".into()),
            });
            registry.add(c);
            self.registered.push(id);
        }
    }
}
