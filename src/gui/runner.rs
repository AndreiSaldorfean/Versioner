//! Runs CLI commands for the desktop pages: preview, review, then apply.
//! Each command runs in this program's own CLI, so both always behave alike.
use super::*;
use std::process::Stdio;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Request {
    /// Arguments that change nothing. Empty if the command has no preview.
    pub preview: Vec<String>,
    /// Arguments that act on the reviewed preview. Empty for read-only commands.
    pub apply: Vec<String>,
    pub stdin: String,
}
impl Request {
    /// A command that previews by default and acts with --apply.
    pub fn guided(args: Vec<String>) -> Self {
        let mut apply = args.clone();
        apply.push("--apply".into());
        Self {
            preview: args,
            apply,
            ..Default::default()
        }
    }
}

struct Done {
    request: Request,
    applied: bool,
    ok: bool,
    text: String,
    state: String,
    note: &'static str,
}

#[derive(Default)]
pub(super) struct Runner {
    pending: Option<Receiver<Done>>,
    place: String,
    done: Option<Done>,
    /// Set after a command acted, so pages reload the repository state.
    pub changed: bool,
}

fn execute(args: &[String], stdin: &str) -> Result<(bool, String)> {
    let mut child = Command::new(std::env::current_exe()?)
        .args(args)
        // Never wait for a terminal prompt the window cannot show.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Cannot run Versioner. Reopen the window if it was updated")?;
    if let Some(mut pipe) = child.stdin.take() {
        // The command may exit without reading its input.
        let _ = pipe.write_all(stdin.as_bytes());
    }
    let output = child.wait_with_output()?;
    let text = [&output.stdout, &output.stderr]
        .map(|bytes| String::from_utf8_lossy(bytes).trim().to_owned())
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Ok((output.status.success(), text))
}

/// The checkout and staged content that a preview was reviewed against.
pub(super) fn state() -> String {
    [
        &["rev-parse", "HEAD"][..],
        &["symbolic-ref", "--quiet", "HEAD"],
        &["diff", "--cached", "--raw", "--no-abbrev"],
    ]
    .map(|args| git(args).unwrap_or_default())
    .join("\n")
}

fn inspect(
    request: Request,
    execute: &impl Fn(&[String], &str) -> Result<(bool, String)>,
    state: &impl Fn() -> String,
) -> Done {
    let state = state();
    let (ok, text) = if request.preview.is_empty() {
        (true, "This command has no preview.".into())
    } else {
        execute(&request.preview, &request.stdin).unwrap_or_else(|e| (false, format!("{e:#}")))
    };
    Done {
        request,
        applied: false,
        ok,
        text,
        state,
        note: "",
    }
}

/// Act only if the plan is still the one on screen. Otherwise show the new one.
fn act(
    reviewed: Done,
    execute: &impl Fn(&[String], &str) -> Result<(bool, String)>,
    state: &impl Fn() -> String,
) -> Done {
    let now = inspect(reviewed.request.clone(), execute, state);
    if !now.ok || now.text != reviewed.text || now.state != reviewed.state {
        return Done {
            note: "The repository changed since your preview, so nothing was done. Review the new result.",
            ..now
        };
    }
    let (ok, text) = execute(&now.request.apply, &now.request.stdin)
        .unwrap_or_else(|e| (false, format!("{e:#}")));
    Done {
        applied: true,
        ok,
        text,
        ..now
    }
}

impl Runner {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    /// Whether a form's command is running or its result is on screen.
    pub fn showing(&self, place: &str) -> bool {
        self.place == place && (self.busy() || self.done.is_some())
    }
    /// Whether a form's command just acted successfully.
    pub fn succeeded(&self, place: &str) -> bool {
        self.place == place && self.done.as_ref().is_some_and(|d| d.applied && d.ok)
    }
    /// Forget the last result, for example after leaving its page.
    pub fn clear(&mut self) {
        if !self.busy() {
            self.done = None;
        }
    }
    pub fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        match rx.try_recv() {
            Ok(done) => {
                self.changed |= done.applied;
                self.done = Some(done);
                self.pending = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.pending = None,
            Err(_) => {}
        }
    }
    fn spawn(&mut self, ctx: egui::Context, job: impl FnOnce() -> Done + Send + 'static) {
        let (tx, rx) = channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }
    /// Show the buttons and the result for one form. `request` is None while
    /// the form is incomplete.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        place: &str,
        request: Option<Request>,
        action: &str,
        enabled: bool,
    ) {
        let idle = enabled && !self.busy();
        let read_only = request.as_ref().is_some_and(|r| r.apply.is_empty());
        let here = self.place == place;
        let current = here
            && self
                .done
                .as_ref()
                .is_some_and(|d| Some(&d.request) == request.as_ref());
        let reviewed =
            current && !read_only && self.done.as_ref().is_some_and(|d| d.ok && !d.applied);
        ui.horizontal(|ui| {
            let label = if read_only { action } else { "Preview" };
            let button = if reviewed {
                Button::new(label).min_size(egui::vec2(125., 34.))
            } else {
                primary(ui, label)
            };
            if ui.add_enabled(idle && request.is_some(), button).clicked()
                && let Some(request) = request.clone()
            {
                self.place = place.into();
                self.done = None;
                self.spawn(ui.ctx().clone(), move || inspect(request, &execute, &state));
            }
            if reviewed
                && ui.add_enabled(idle, primary(ui, action)).clicked()
                && let Some(done) = self.done.take()
            {
                self.spawn(ui.ctx().clone(), move || act(done, &execute, &state));
            }
            if self.busy() && self.place == place {
                ui.spinner();
                ui.label("Working…");
            }
        });
        let Some(done) = self.done.as_ref().filter(|_| self.place == place) else {
            return;
        };
        if !done.applied && !current {
            ui.colored_label(colors(ui).release, "The form changed. Preview it again.");
            return;
        }
        if !done.note.is_empty() {
            ui.colored_label(colors(ui).release, done.note);
        }
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (color, label) = match (done.ok, done.applied) {
                    (false, _) => (colors(ui).hotfix, "Failed"),
                    (true, true) => (colors(ui).ink, "Done"),
                    (true, false) if done.request.apply.is_empty() => (colors(ui).ink, "Result"),
                    (true, false) => (colors(ui).release, "Preview   /   nothing has changed yet"),
                };
                ui.colored_label(color, label);
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(done.text.clone());
                }
            });
            ScrollArea::vertical()
                .id_salt(("result", place))
                .max_height(300.)
                .show(ui, |ui| {
                    // The buttons replace the CLI's advice to add --apply.
                    let text = done
                        .text
                        .lines()
                        .filter(|l| !l.starts_with("Preview only."))
                        .collect::<Vec<_>>()
                        .join("\n");
                    ui.add(egui::Label::new(R::new(text).monospace()).selectable(true));
                });
            if !done.applied && !done.request.apply.is_empty() && done.ok {
                ui.small(format!(
                    "Runs  versioner {}",
                    done.request
                        .apply
                        .iter()
                        .map(|a| quote(a))
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
            }
        });
    }
}

/// Show an argument the way a shell needs it.
pub(super) fn quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_=./:,@+".contains(c))
    {
        arg.into()
    } else {
        format!("'{}'", arg.replace('\'', r"'\''"))
    }
}

#[test]
fn apply_requires_the_reviewed_plan() {
    use std::cell::RefCell;
    let calls = RefCell::new(Vec::new());
    let plan = RefCell::new("v1.0.0".to_owned());
    let head = RefCell::new("a".to_owned());
    let run = |args: &[String], _: &str| {
        calls.borrow_mut().push(args.join(" "));
        Ok((true, plan.borrow().clone()))
    };
    let at = || head.borrow().clone();
    let request = Request::guided(vec!["release".into(), "tag".into()]);
    let applied = act(inspect(request.clone(), &run, &at), &run, &at);
    assert!(applied.applied);
    assert_eq!(calls.borrow().last().unwrap(), "release tag --apply");
    for change in [&plan, &head] {
        let reviewed = inspect(request.clone(), &run, &at);
        change.borrow_mut().push('1');
        let stopped = act(reviewed, &run, &at);
        assert!(!stopped.applied && !stopped.note.is_empty());
        assert_eq!(calls.borrow().last().unwrap(), "release tag");
    }
}

#[test]
fn quoting_keeps_arguments_intact() {
    assert_eq!(quote("--base=main"), "--base=main");
    assert_eq!(quote("it's done"), r"'it'\''s done'");
}
