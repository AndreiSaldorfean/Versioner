use super::*;
use policy::Strategy;
use runner::Request;
use theme::{check, radio};

#[derive(Default)]
pub(super) struct Dashboard {
    checks: String,
    view: View,
    snapshot: String,
    approving: bool,
    /// The guided step to show. None follows the repository.
    step: Option<Guided>,
    description: String,
    milestone: String,
    bump_cargo: bool,
    base: String,
    allow_build: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Guided {
    Start,
    Pull,
    Tag,
}

/// The guided step that fits the repository state in a readiness report.
fn guided_step(info: &Value, main: &str) -> Guided {
    let checkout = info["checkout"].as_str().unwrap_or_default();
    if !info["pending_release"].is_null() || (info["branch"] == main && info["tag"].is_string()) {
        Guided::Tag
    } else if checkout.starts_with("release/") {
        Guided::Pull
    } else {
        Guided::Start
    }
}
impl Dashboard {
    pub(super) fn show_policy(&mut self, p: &Policy) {
        self.checks = p.release.required_checks.join(", ");
    }
    pub(super) fn open(&mut self, stop: map::Stop) {
        self.step = Some(match stop {
            map::Stop::ReleasePrs => Guided::Pull,
            map::Stop::Tag => Guided::Tag,
            _ => Guided::Start,
        });
    }
    pub(super) fn follow_repository(&mut self) {
        self.step = None;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum View {
    #[default]
    Auto,
    Develop,
    Current,
}

#[derive(Debug, PartialEq)]
enum Step {
    Prepare,
    Tag,
    Guide(String),
}

fn next_step(flow: bool, main: &str, branch: &str, checkout: &str, ready: bool) -> Step {
    if !ready {
        return Step::Guide(String::new());
    }
    if branch == main {
        return Step::Tag;
    }
    if flow && branch == "develop" && !checkout.starts_with("release/") {
        return Step::Prepare;
    }
    let hint = if !flow {
        format!("Merge your changes into {main}, check it out and refresh to create the tag.")
    } else if branch.starts_with("release/")
        || branch.starts_with("hotfix/")
        || checkout.starts_with("release/")
    {
        format!(
            "Merge the release or hotfix into {main} and develop using merge commits. Then use Tag and publish."
        )
    } else {
        "Merge this work into develop first. Select Develop to see what can ship.".into()
    };
    Step::Guide(hint)
}

fn inspect_dashboard(r: &Rules, view: View) -> Result<Value> {
    let checkout = current().context("Check out a branch before releasing.")?;
    let main = &r.policy.branch.main;
    let here = match view {
        View::Current => true,
        View::Develop => false,
        View::Auto => {
            checkout == *main || checkout.starts_with("release/") || checkout.starts_with("hotfix/")
        }
    };
    let mut report = readiness::inspect(r, here)?;
    if view == View::Auto && r.gitflow() && checkout == *main && report["tag"].is_null() {
        report = readiness::inspect(r, false).context(
            "No release pending on the production branch. Check that local develop exists.",
        )?;
    }
    report["checkout"] = json!(checkout);
    if r.gitflow() && report["branch"] == "develop" && report["ready"] == true {
        let version = report["next"].as_str().unwrap();
        let main_ref = format!("refs/heads/{main}");
        if let Ok(tip) = git(&["rev-parse", "--verify", &main_ref])
            && gitflow::before_tag(&tip).is_ok()
            && let Ok(preview) = crate::preview_at(r, None, tip)
            && preview["tag"].is_string()
        {
            report["guide"] = json!(format!(
                "{} is waiting on {main}. Use Tag and publish below.",
                preview["tag"].as_str().unwrap()
            ));
        } else if let Some(existing) = git(&[
            "for-each-ref",
            "--format=%(refname:strip=2)",
            "refs/heads/release/",
        ])?
        .lines()
        .find(|branch| {
            r.branch
                .captures(branch)
                .is_some_and(|c| &c["description"] == version)
        }) {
            report["guide"] = json!(format!(
                "Branch {existing} already exists. Check it out and open its pull requests, or merge them and use Tag and publish."
            ));
        }
    }
    if report["ready"] == true && report["guide"].is_null() {
        let tagging = report["branch"] == *main;
        let preparing = r.gitflow() && report["branch"] == "develop";
        if tagging || preparing {
            let check = clean_tree(!tagging).and_then(|_| {
                if tagging {
                    diagnostics::policy_at(r, report["head"].as_str().unwrap(), main)?;
                }
                Ok(())
            });
            if let Err(e) = check {
                report["ready"] = json!(false);
                report["blockers"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(e.to_string()));
            }
        }
    }
    Ok(report)
}

impl Dashboard {
    pub(super) fn settings(&mut self, ui: &mut Ui, p: &mut Policy) {
        let config = &mut p.release;
        label(ui, "When to release");
        let before = config.strategy == Strategy::Milestone;
        let mut planned = before;
        radio(ui, &mut planned, false, "When you decide");
        radio(
            ui,
            &mut planned,
            true,
            "When every issue in a GitHub milestone is done",
        );
        if planned != before {
            config.strategy = if planned {
                Strategy::Milestone
            } else {
                Strategy::Manual
            };
            config.milestone = planned.then_some(1);
        }
        if planned {
            gap(ui);
            label(ui, "Milestone number");
            let number = config.milestone.get_or_insert(1);
            ui.add_sized(
                [120., 44.],
                egui::DragValue::new(number).range(1..=u64::MAX),
            );
            help(ui, "Keep the release ticket outside this milestone.");
        }
        gap(ui);
        field(ui, "Required GitHub checks", &mut self.checks);
        help(
            ui,
            "Optional. Separate the names with commas. All must pass on the released commit.",
        );
        config.required_checks = self
            .checks
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        gap(ui);
        field(ui, "First version", &mut config.initial);
        help(ui, "Used until the first release tag exists.");
        gap(ui);
        field(ui, "Tag pattern", &mut config.tag_format);
        let example = config.tag_format.replace("{version}", "1.2.0");
        help(ui, &format!("Example: {example}"));
        gap(ui);
        check(
            ui,
            &mut config.changelog,
            "Write release notes and CHANGELOG.md with git-cliff",
        );
    }
}

impl Editor {
    pub(super) fn release(&mut self, ui: &mut Ui, p: &mut Policy) {
        ui.spacing_mut().item_spacing.y = 7.;
        let flow = p.workflow.as_ref().is_some_and(|w| w.gitflow);
        let enabled = self.ready(ui);
        let main = &p.branch.main;
        let d = &mut self.dashboard;
        let previous = d.view;
        let refresh = ui
            .horizontal_wrapped(|ui| {
                if flow {
                    ui.selectable_value(&mut d.view, View::Auto, "Next step");
                    ui.selectable_value(&mut d.view, View::Develop, "Develop");
                    ui.selectable_value(&mut d.view, View::Current, "Current branch");
                }
                ui.add_enabled(
                    self.pending.is_none() && !self.runner.busy(),
                    Button::new("Refresh"),
                )
                .clicked()
            })
            .inner;
        if !flow {
            ui.label(format!("Create release tags on {main}."));
        }
        self.release_review(ui, p, refresh || previous != self.dashboard.view, flow);
        if flow {
            ui.add_space(6.);
            ui.separator();
            self.guided(ui, p, enabled);
        }
    }

    fn guided(&mut self, ui: &mut Ui, p: &Policy, enabled: bool) {
        let main = &p.branch.main;
        let suggested = serde_json::from_str::<Value>(&self.output)
            .map_or(Guided::Start, |info| guided_step(&info, main));
        // Keep a result visible even when it moved the repository a step on.
        let shown = [
            (Guided::Start, "release start"),
            (Guided::Pull, "release pr"),
            (Guided::Tag, "release tag"),
        ]
        .into_iter()
        .find(|(_, place)| self.runner.showing(place))
        .map(|(step, _)| step);
        let d = &mut self.dashboard;
        let mut step = d.step.or(shown).unwrap_or(suggested);
        ui.horizontal_wrapped(|ui| {
            for (value, label) in [
                (Guided::Start, "1  Start release"),
                (Guided::Pull, "2  Open pull requests"),
                (Guided::Tag, "3  Tag and publish"),
            ] {
                if ui.selectable_value(&mut step, value, label).clicked() {
                    d.step = Some(value);
                }
            }
        });
        let mut args = vec!["release".to_owned()];
        let describe = |args: &mut Vec<String>, text: &str| {
            if !text.trim().is_empty() {
                args.push(format!("--description={}", text.trim()));
            }
        };
        match step {
            Guided::Start => {
                ui.label("Create the release branch and record the release notes in CHANGELOG.md.");
                field(ui, "Description (optional)", &mut d.description);
                args.push("start".into());
                describe(&mut args, &d.description);
                let mut valid = true;
                if p.workflow.as_ref().is_some_and(|w| w.tickets) {
                    valid = work::optional_number(
                        ui,
                        "Milestone for the release issue (optional)",
                        &mut d.milestone,
                    );
                    if !d.milestone.trim().is_empty() {
                        args.push(format!("--milestone={}", d.milestone.trim()));
                    }
                }
                ui.checkbox(
                    &mut d.bump_cargo,
                    "Also set the new version in Cargo.toml and Cargo.lock",
                );
                if d.bump_cargo {
                    args.push("--bump-cargo".into());
                }
                let request = valid.then(|| Request::guided(args));
                self.runner
                    .show(ui, "release start", request, "Start release", enabled);
            }
            Guided::Pull => {
                ui.label(format!(
                    "Run this on the release branch. It pushes the branch and opens pull requests into {main} and develop."
                ));
                field(ui, "Replace the description (optional)", &mut d.description);
                field(ui, "Only this target branch (optional)", &mut d.base);
                args.push("pr".into());
                describe(&mut args, &d.description);
                if !d.base.trim().is_empty() {
                    args.push(format!("--base={}", d.base.trim()));
                }
                self.runner.show(
                    ui,
                    "release pr",
                    Some(Request::guided(args)),
                    "Push and open",
                    enabled,
                );
                help(
                    ui,
                    "Merge both on GitHub with merge commits. Keep the branch until the release is tagged.",
                );
            }
            Guided::Tag => {
                ui.label(format!(
                    "Tag the merged release or hotfix on {main}, push the tag and publish the GitHub Release."
                ));
                args.push("tag".into());
                let mut request = Request::guided(args);
                if p.release
                    .assets
                    .as_ref()
                    .is_some_and(|a| !a.build.is_empty() || !a.check.is_empty())
                {
                    ui.checkbox(
                        &mut d.allow_build,
                        "I reviewed the tagged build and check commands and trust them",
                    );
                    if d.allow_build {
                        request.apply.push("--allow-build".into());
                    }
                }
                self.runner.show(
                    ui,
                    "release tag",
                    Some(request),
                    "Tag, push and publish",
                    enabled,
                );
            }
        }
    }

    fn release_review(&mut self, ui: &mut Ui, p: &Policy, refresh: bool, flow: bool) {
        let d = &mut self.dashboard;
        let view = d.view;
        let yaml = serde_yaml::to_string(p).unwrap();
        let snapshot = format!("{view:?} {yaml}");
        if (refresh || self.output.is_empty()) && self.pending.is_none() {
            d.snapshot = snapshot;
            d.approving = false;
            self.run(ui.ctx().clone(), move || {
                Ok(serde_json::to_string(&inspect_dashboard(
                    &validate(&yaml)?,
                    view,
                )?)?)
            });
            return;
        }
        if self.pending.is_some() {
            ui.spinner();
            return;
        }
        if snapshot != d.snapshot {
            d.approving = false;
            ui.colored_label(
                colors(ui).release,
                "Settings changed. Click Refresh to check the new release plan.",
            );
            return;
        }
        let Ok(info) = serde_json::from_str::<Value>(&self.output) else {
            if self.output.starts_with("Error:") {
                ui.colored_label(colors(ui).release, &self.output);
                ui.label("Resolve the problem, then click Refresh to try again.");
            } else {
                ui.colored_label(colors(ui).ink, &self.output);
            }
            return;
        };
        if let Some(message) = info["pending_release"]["message"].as_str() {
            // This report has no version plan. The merged release comes first.
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.colored_label(
                    colors(ui).release,
                    "A merged release is waiting for its tag",
                );
                ui.label(message);
            });
            return;
        }
        let ready = info["ready"] == true;
        let head = info["head"].as_str().unwrap();
        let idle = info["tag"].is_null() && info["blockers"] == json!(["No version bump pending"]);
        let tag = info["tag"].as_str().unwrap_or("No pending tag");
        let main = &p.branch.main;
        let branch = info["branch"].as_str().unwrap();
        let checkout = info["checkout"].as_str().unwrap_or(branch);
        let step = info["guide"]
            .as_str()
            .map(|text| Step::Guide(text.into()))
            .unwrap_or_else(|| next_step(flow, main, branch, checkout, ready));
        ui.label(format!(
            "Checked out on {checkout}   ·   Reviewing {branch}"
        ));
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(R::new(info["current"].as_str().unwrap()).size(20.));
                if idle {
                    ui.label("No release pending");
                    return;
                }
                let (rect, _) = ui.allocate_exact_size(egui::vec2(28., 24.), egui::Sense::hover());
                ui.painter().arrow(
                    rect.left_center(),
                    egui::vec2(26., 0.),
                    egui::Stroke::new(1.6, colors(ui).ink),
                );
                ui.label(R::new(tag).size(20.).strong());
                ui.colored_label(
                    if ready {
                        colors(ui).ink
                    } else {
                        colors(ui).release
                    },
                    if !ready {
                        "Blocked"
                    } else {
                        match step {
                            Step::Tag => "Ready to tag",
                            Step::Prepare => "Ready to start",
                            Step::Guide(_) => "Preview only",
                        }
                    },
                );
            });
            let commits = info["commits"].as_array().unwrap();
            ui.monospace(format!(
                "{}   {}    {} commits",
                info["branch"].as_str().unwrap(),
                &head[..8],
                commits.len()
            ));
            ui.horizontal_wrapped(|ui| {
                for impact in ["major", "minor", "patch", "none"] {
                    let count = commits.iter().filter(|c| c["bump"] == impact).count();
                    if count > 0 {
                        ui.label(format!(
                            "{count} {}",
                            if impact == "none" { "no bump" } else { impact }
                        ));
                    }
                }
            });
            if let Step::Guide(hint) = &step
                && !hint.is_empty()
            {
                ui.label(hint);
            }
            if let Some(title) = info["milestone"]["title"].as_str() {
                let m = &info["milestone"];
                ui.strong(title);
                let total = m["total"].as_u64().unwrap();
                let done = m["completed"].as_u64().unwrap();
                ui.add(
                    egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                        .fill(colors(ui).ink)
                        .text(format!("{done} / {total} issues complete")),
                );
                ui.collapsing("Milestone issues", |ui| {
                    for item in m["issues"].as_array().unwrap() {
                        ui.label(format!(
                            "{}  #{}  {}",
                            if item["done"] == true { "Done" } else { "Open" },
                            item["number"],
                            item["title"].as_str().unwrap_or("")
                        ));
                    }
                });
            }
            for check in info["checks"].as_array().unwrap() {
                if check["passed"] == true {
                    ui.colored_label(
                        colors(ui).ink,
                        format!("Passed   {}", check["name"].as_str().unwrap()),
                    );
                }
            }
            if idle {
                ui.label(if flow && branch == "develop" {
                    "Merge a feature or fix into develop, then refresh."
                } else {
                    "No commits in this preview require a version bump."
                });
            } else {
                for stop in info["blockers"].as_array().unwrap() {
                    ui.colored_label(colors(ui).release, stop.as_str().unwrap());
                }
            }
            if let Some(warnings) = info["warnings"].as_array()
                && !warnings.is_empty()
            {
                ui.collapsing(format!("Workflow notes ({})", warnings.len()), |ui| {
                    for warning in warnings {
                        ui.label(warning.as_str().unwrap_or_default());
                    }
                });
            }
            ui.collapsing("Changes and commit ID", |ui| {
                ui.monospace(head);
                for item in commits {
                    ui.label(item["title"].as_str().unwrap());
                }
            });
        });
        if step == Step::Tag && !flow {
            ui.label(
                "Create a local Git tag. Packaging and GitHub publication are separate steps.",
            );
            if !d.approving && ui.add(primary(ui, &format!("Release {tag}…"))).clicked() {
                d.approving = true;
            }
            if d.approving {
                ui.label(format!("Create local tag {tag} on {main}?"));
                ui.monospace(head);
                if ui.add(primary(ui, "Confirm local tag")).clicked() {
                    let head = head.to_owned();
                    let tag = tag.to_owned();
                    d.approving = false;
                    self.run(ui.ctx().clone(), move || {
                        let saved = reviewed_policy(&yaml)?;
                        crate::preview(&saved, Some((tag.clone(), head)))?;
                        let next = if saved.policy.release.assets.is_some() {
                            " Open Release package for standalone asset instructions."
                        } else if saved.policy.release.package.is_some() {
                            " Open Release package to preview and build the ZIP."
                        } else {
                            ""
                        };
                        Ok(format!("Created local tag {tag}.{next}"))
                    });
                } else if ui.button("Cancel").clicked() {
                    d.approving = false;
                }
            }
        }
    }
}

fn reviewed_policy(yaml: &str) -> Result<Rules> {
    let path = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?).join("versioner.yaml");
    let saved = Rules::parse(&fs::read_to_string(path)?)?;
    ensure!(
        serde_yaml::to_string(&saved.policy)? == yaml,
        "Save and commit the reviewed policy first"
    );
    Ok(saved)
}

#[test]
fn dashboard_does_not_change_reviewed_policy() -> Result<()> {
    let mut p = Rules::parse(include_str!("../default.yaml"))?.policy;
    for strategy in [Strategy::Manual, Strategy::Milestone] {
        p.release.strategy = strategy;
        if p.release.strategy == Strategy::Milestone {
            p.release.milestone = Some(7);
        }
        let yaml = serde_yaml::to_string(&p)?;
        let mut editor = Editor {
            ..Default::default()
        };
        editor.show_policy(&p);
        editor.dashboard.snapshot = format!("Auto {yaml}");
        editor.output=json!({"head":"a".repeat(40),"branch":"develop","current":"1.0.0","tag":"v1.1.0","commits":[],"checks":[],"blockers":[],"ready":true,"milestone":{"title":"First milestone","total":2,"completed":2,"issues":[]}}).to_string();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| editor.release(ui, &mut p));
        output.textures_delta.clear();
        assert_eq!(yaml, serde_yaml::to_string(&p)?);
        assert!(editor.pending.is_none());
    }
    Ok(())
}

#[test]
fn release_action_follows_the_reviewed_branch() {
    assert_eq!(
        next_step(true, "master", "master", "master", true),
        Step::Tag
    );
    assert_eq!(
        next_step(true, "main", "develop", "develop", true),
        Step::Prepare
    );
    assert_eq!(
        next_step(true, "main", "develop", "main", true),
        Step::Prepare
    );
    for (branch, checkout, ready) in [
        ("develop", "release/0.1.0", true),
        ("feature/test", "feature/test", true),
        ("main", "main", false),
        ("hotfix/test", "hotfix/test", true),
    ] {
        assert!(matches!(
            next_step(true, "main", branch, checkout, ready),
            Step::Guide(_)
        ));
    }
}

#[test]
fn guided_step_follows_the_repository() {
    let step = |info: Value| guided_step(&info, "main");
    let develop = json!({"branch":"develop","checkout":"develop","tag":"v1.0.0"});
    assert_eq!(step(develop), Guided::Start);
    let release = json!({"branch":"release/1.0.0","checkout":"release/1.0.0","tag":"v1.0.0"});
    assert_eq!(step(release), Guided::Pull);
    let merged = json!({"branch":"main","checkout":"main","tag":"v1.0.0"});
    assert_eq!(step(merged), Guided::Tag);
    let pending = json!({"branch":"develop","checkout":"release/1.0.0","tag":null,"pending_release":{"message":"Untagged"}});
    assert_eq!(step(pending), Guided::Tag);
}

// readiness leaves out the version plan while a merged release has no tag.
#[test]
fn pending_release_report_is_shown() -> Result<()> {
    let mut p = Rules::parse(include_str!("../default.yaml"))?.policy;
    let mut editor = Editor {
        ..Default::default()
    };
    editor.show_policy(&p);
    editor.dashboard.snapshot = format!("Auto {}", serde_yaml::to_string(&p)?);
    editor.output = json!({"branch":"develop","head":"a".repeat(40),"ready":false,"pending_release":{"tag":"v1.0.0","message":"Release v1.0.0 is untagged"},
        "blockers":["Release v1.0.0 is untagged"],"warnings":[],"tag":null,"next":null,"commits":[],"changelog":"","created":false,"checkout":"develop"}).to_string();
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut output = ctx.run_ui(Default::default(), |ui| editor.release(ui, &mut p));
    output.textures_delta.clear();
    assert!(editor.pending.is_none());
    Ok(())
}
