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
    /// The same command with machine-readable output, for plans built from it.
    pub fn json(mut self) -> Self {
        for args in [&mut self.preview, &mut self.apply] {
            if !args.is_empty() {
                args.push("--json".into());
            }
        }
        self
    }
    /// What to type in a terminal. Long messages are shortened for display.
    pub fn command(&self, short: bool) -> String {
        let args = if self.apply.is_empty() {
            &self.preview
        } else {
            &self.apply
        };
        let words = args
            .iter()
            .filter(|a| *a != "--json")
            .map(|arg| match arg.split_once('\n') {
                Some((first, _)) if short => quote(&format!("{first} …")),
                _ => quote(arg),
            });
        std::iter::once("versioner".to_owned())
            .chain(words)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Clone)]
struct Done {
    request: Request,
    applied: bool,
    ok: bool,
    text: String,
    state: String,
    note: &'static str,
}

/// What the plan panel shows for the request on screen.
#[derive(Debug, PartialEq)]
pub(super) enum Status {
    /// There is no request, or its form changed since the last check.
    Stale,
    Checking,
    /// The finished preview matches the form. The note explains a changed plan.
    Ready(&'static str),
    Failed(String),
    Working,
    /// The command ran and failed.
    Broke(String),
}

/// A command that acted successfully.
pub(super) struct Finished {
    pub place: String,
    pub request: Request,
    pub text: String,
}

/// How long typing pauses before a local preview runs.
const PAUSE: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Default)]
pub(super) struct Runner {
    /// A preview in the background. A newer one replaces it.
    preview: Option<(Request, Receiver<Done>)>,
    /// The command that is acting.
    acting: Option<Receiver<Done>>,
    typed: Option<(Request, std::time::Instant)>,
    /// Check the next request at once, for example after its step opened.
    fresh: bool,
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

/// The report in a command's output. Warnings may follow it.
pub(super) fn report(text: &str) -> Option<Value> {
    serde_json::Deserializer::from_str(text)
        .into_iter::<Value>()
        .next()?
        .ok()
        .filter(Value::is_object)
}
fn message(text: &str) -> String {
    report(text)
        .and_then(|v| v["error"].as_str().map(String::from))
        .unwrap_or_else(|| text.into())
}

impl Runner {
    /// A command is acting, so nothing else may start.
    pub fn busy(&self) -> bool {
        self.acting.is_some()
    }
    /// Forget the last result, for example after leaving its page.
    pub fn clear(&mut self) {
        if !self.busy() {
            self.done = None;
            self.preview = None;
            self.typed = None;
            self.place.clear();
        }
    }
    /// Check the plan again, even if the form did not change.
    pub fn refresh(&mut self) {
        self.fresh = true;
    }
    pub fn poll(&mut self) {
        use std::sync::mpsc::TryRecvError::Disconnected;
        if let Some((_, rx)) = &self.preview {
            match rx.try_recv() {
                Ok(done) => {
                    self.done = Some(done);
                    self.preview = None;
                }
                Err(Disconnected) => self.preview = None,
                Err(_) => {}
            }
        }
        if let Some(rx) = &self.acting {
            match rx.try_recv() {
                Ok(done) => {
                    self.changed |= done.applied;
                    self.done = Some(done);
                    self.acting = None;
                }
                Err(Disconnected) => self.acting = None,
                Err(_) => {}
            }
        }
    }
    /// Take the result of a command that acted, if it succeeded.
    pub fn finished(&mut self) -> Option<Finished> {
        let done = self.done.take_if(|d| d.applied && d.ok)?;
        Some(Finished {
            place: self.place.clone(),
            request: done.request,
            text: done.text,
        })
    }
    fn start(&mut self, ctx: &egui::Context, request: Request) {
        let (tx, rx) = channel();
        self.preview = Some((request.clone(), rx));
        self.done = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(inspect(request, &execute, &state));
            ctx.request_repaint();
        });
    }
    fn matches(&self, request: &Request) -> Option<&Done> {
        self.done.as_ref().filter(|d| d.request == *request)
    }

    /// Keep the preview of a step up to date. A `live` request is local, so it
    /// also runs shortly after typing stops. Others run when the step opens.
    pub fn follow(
        &mut self,
        ctx: &egui::Context,
        place: &str,
        request: Option<&Request>,
        live: bool,
    ) {
        if self.busy() {
            return;
        }
        if self.place != place {
            self.clear();
            self.place = place.into();
            self.fresh = true;
        }
        let Some(request) = request else {
            self.typed = None;
            // Opening an incomplete form does not check it later by surprise.
            self.fresh = false;
            return;
        };
        if std::mem::take(&mut self.fresh) {
            return self.start(ctx, request.clone());
        }
        let known = self.matches(request).is_some()
            || self.preview.as_ref().is_some_and(|(r, _)| r == request);
        if known || !live {
            self.typed = None;
            return;
        }
        let now = std::time::Instant::now();
        let since = match &self.typed {
            Some((typed, at)) if typed == request => *at,
            _ => {
                self.typed = Some((request.clone(), now));
                now
            }
        };
        let waited = now.duration_since(since);
        if waited >= PAUSE {
            self.typed = None;
            self.start(ctx, request.clone());
        } else {
            ctx.request_repaint_after(PAUSE - waited);
        }
    }

    pub fn status(&self, request: Option<&Request>, live: bool) -> Status {
        if self.busy() {
            return Status::Working;
        }
        let Some(request) = request else {
            return Status::Stale;
        };
        if self.fresh || self.preview.as_ref().is_some_and(|(r, _)| r == request) {
            return Status::Checking;
        }
        match self.matches(request) {
            Some(d) if d.applied => Status::Broke(message(&d.text)),
            Some(d) if d.ok => Status::Ready(d.note),
            Some(d) if d.note.is_empty() => Status::Failed(message(&d.text)),
            Some(d) => Status::Failed(format!("{}\n{}", d.note, message(&d.text))),
            None if live => Status::Checking,
            None => Status::Stale,
        }
    }

    /// The CLI's report for this request, or None while it is being checked
    /// or after it failed.
    pub fn plan(&self, request: &Request) -> Option<Value> {
        let done = self.matches(request).filter(|d| d.ok)?;
        report(&done.text)
    }

    /// Check the plan again and act only if it did not change.
    pub fn apply(&mut self, ctx: &egui::Context) {
        let ready = |d: &Done| d.ok && !d.applied && !d.request.apply.is_empty();
        if self.busy() || self.preview.is_some() {
            return;
        }
        let Some(reviewed) = self.done.clone().filter(ready) else {
            return;
        };
        let (tx, rx) = channel();
        self.acting = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(act(reviewed, &execute, &state));
            ctx.request_repaint();
        });
    }

    /// Two-step buttons and the result, for commands that run only when
    /// pressed.
    pub fn show(&mut self, ui: &mut Ui, place: &str, request: &Request, name: &str, enabled: bool) {
        let checking = self.preview.is_some() && self.place == place;
        let idle = enabled && !self.busy() && !checking;
        let read_only = request.apply.is_empty();
        let unseen = request.preview.is_empty();
        let here = self.place == place;
        let current = here && self.matches(request).is_some();
        let reviewed =
            current && !read_only && self.done.as_ref().is_some_and(|d| d.ok && !d.applied);
        let run = format!("Run {name}");
        let mut apply = false;
        if reviewed && unseen {
            let text = format!("versioner {name} has no preview. Run it now?");
            theme::notice(ui, colors(ui).release, "Please confirm.", &text, |ui| {
                ui.horizontal(|ui| {
                    apply = ui.add_enabled(idle, primary(ui, &run)).clicked();
                    if ui.add_enabled(idle, secondary("Cancel")).clicked() {
                        self.clear();
                    }
                });
            });
        } else {
            let preview = format!("Preview {name}");
            let ask = format!("Run {name}…");
            let label = match (read_only, unseen) {
                (true, _) => "Run",
                (_, true) => &ask,
                _ => &preview,
            };
            if unseen {
                help(ui, "This command has no preview. It asks before it runs.");
            }
            ui.horizontal(|ui| {
                let button = if reviewed {
                    secondary(label)
                } else {
                    primary(ui, label)
                };
                if ui.add_enabled(idle, button).clicked() {
                    self.place = place.into();
                    self.start(ui.ctx(), request.clone());
                }
                if reviewed {
                    apply = ui.add_enabled(idle, primary(ui, &run)).clicked();
                }
                if checking || (self.busy() && here) {
                    ui.spinner();
                    ui.label("Working…");
                }
            });
        }
        if apply {
            self.apply(ui.ctx());
        }
        let Some(done) = self.done.as_ref().filter(|_| here) else {
            return;
        };
        if unseen && !done.applied {
            return;
        }
        gap(ui);
        let c = colors(ui);
        if !done.applied && !current {
            help(ui, "The form changed. Preview it again.");
            return;
        }
        if !done.note.is_empty() {
            theme::notice(ui, c.release, "Nothing was done.", done.note, |_| {});
            gap(ui);
        }
        let label = match (done.ok, done.applied) {
            (false, _) => "Failed",
            (true, true) => "Done",
            (true, false) if read_only => "Result",
            (true, false) => "Preview, nothing has changed yet",
        };
        output(ui, place, label, &done.text, !done.ok);
    }
}

/// A command's own output with a Copy button.
pub(super) fn output(ui: &mut Ui, id: &str, title: &str, text: &str, failed: bool) {
    let c = colors(ui);
    ui.horizontal(|ui| {
        label(ui, title);
        if theme::link(ui, "Copy").clicked() {
            ui.ctx().copy_text(text.into());
        }
    });
    // The buttons replace the CLI's advice to add --apply.
    let shown = text
        .lines()
        .filter(|l| !l.starts_with("Preview only."))
        .collect::<Vec<_>>()
        .join("\n");
    Frame::new()
        .fill(c.ground)
        .stroke(egui::Stroke::new(
            1.,
            if failed { c.hotfix } else { c.line },
        ))
        .inner_margin(12)
        .corner_radius(4)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical()
                .id_salt(("result", id))
                .max_height(320.)
                .show(ui, |ui| {
                    let text = R::new(shown).font(theme::mono(14.));
                    ui.add(egui::Label::new(text).wrap().selectable(true));
                });
        });
}

/// Show an argument the way a shell needs it.
pub(super) fn quote(arg: &str) -> String {
    let plain = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_=./:,@+".contains(c))
    };
    if plain(arg) {
        return arg.into();
    }
    let quoted = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
    match arg.split_once('=') {
        Some((name, value)) if name.starts_with("--") && plain(name) => {
            format!("{name}={}", quoted(value))
        }
        _ => quoted(arg),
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
    assert_eq!(quote("--title=Add a log"), "--title='Add a log'");
    assert_eq!(quote("it's done"), r"'it'\''s done'");
}

#[test]
fn reports_survive_warnings() {
    let text = "{\"error\":\"No branch\"}\nwarning: something";
    assert_eq!(report(text).unwrap()["error"], "No branch");
    assert_eq!(message(text), "No branch");
    assert_eq!(message("plain failure"), "plain failure");
}

// An old preview must not enable the button for a form that changed since.
#[test]
fn status_follows_the_form() {
    let old = Request::guided(vec!["sync".into()]).json();
    let new = Request::guided(vec!["finish".into()]).json();
    let mut runner = Runner {
        done: Some(inspect(
            old.clone(),
            &|_, _| Ok((true, "{}".into())),
            &String::new,
        )),
        place: "sync".into(),
        ..Default::default()
    };
    assert_eq!(runner.status(Some(&old), false), Status::Ready(""));
    assert_eq!(runner.status(Some(&new), false), Status::Stale);
    assert_eq!(runner.status(Some(&new), true), Status::Checking);
    assert_eq!(runner.status(None, true), Status::Stale);
    assert!(runner.plan(&new).is_none());
    runner.refresh();
    assert_eq!(runner.status(Some(&old), false), Status::Checking);

    // A command that failed while acting reports an error, not a plan.
    runner.done = Some(Done {
        request: old.clone(),
        applied: true,
        ok: false,
        text: r#"{"error":"no access"}"#.into(),
        state: String::new(),
        note: "",
    });
    runner.fresh = false;
    assert_eq!(
        runner.status(Some(&old), false),
        Status::Broke("no access".into())
    );
    assert!(runner.plan(&old).is_none());
    assert!(runner.finished().is_none());
}
