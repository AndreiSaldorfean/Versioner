use super::*;
use policy::Strategy;

#[derive(Default)]
pub(super) struct Dashboard {
    checks: String,
    issue: String,
    view: View,
    snapshot: String,
    approving: bool,
    remote: bool,
}
impl Dashboard {
    pub(super) fn new(p: &Policy) -> Self {
        Self {
            checks: p.release.required_checks.join(", "),
            ..Default::default()
        }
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
            "Merge the release or hotfix into {main} and develop using merge commits. Then check out {main} and refresh."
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
                "{} is waiting on {main}. Check out {main}, select Next step and refresh to review the tag.",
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
                "Branch {existing} already exists. Review it and merge into {main} and develop, then check out {main} and refresh."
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
    fn settings(&mut self, ui: &mut Ui, p: &mut Policy) {
        let config = &mut p.release;
        ui.spacing_mut().item_spacing.y = 6.;
        ui.colored_label(MINT, "Release timing");
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_value(&mut config.strategy, Strategy::Manual, "Manual")
                .changed()
            {
                config.milestone = None;
            }
            ui.selectable_value(
                &mut config.strategy,
                Strategy::Milestone,
                "GitHub milestone",
            );
        });
        if config.strategy == Strategy::Milestone {
            ui.horizontal(|ui| {
                ui.label("Milestone number");
                ui.add(egui::DragValue::new(config.milestone.get_or_insert(1)).range(1..=u64::MAX));
            });
            ui.label("Complete every issue first. Keep the release ticket outside this milestone.");
        } else {
            ui.label("You decide when to release. No milestone is required.");
        }
        ui.add_space(6.);
        ui.separator();
        ui.colored_label(MINT, "Release rules");
        field(ui, "Required GitHub checks (optional)", &mut self.checks);
        ui.label("Enter check names separated by commas. All must pass on this commit.");
        config.required_checks = self
            .checks
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        ui.collapsing("Version and changelog", |ui| {
            ui.label(
                "Use the initial version until the first release tag. The pattern names each tag.",
            );
            field(ui, "Initial version", &mut config.initial);
            field(ui, "Tag pattern", &mut config.tag_format);
            ui.checkbox(
                &mut config.changelog,
                "Render release notes and CHANGELOG.md with git-cliff",
            );
        });
    }
}

impl Editor {
    pub(super) fn release(&mut self, ui: &mut Ui, p: &mut Policy) {
        ui.spacing_mut().item_spacing.y = 7.;
        let flow = p.workflow.as_ref().is_some_and(|w| w.gitflow);
        let tickets = p.workflow.as_ref().is_some_and(|w| w.tickets);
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
                ui.add_enabled(self.pending.is_none(), Button::new("Refresh"))
                    .clicked()
            })
            .inner;
        ui.label(if flow {
            format!(
                "1. Prepare on develop     2. Merge into {main} and develop     3. Tag on {main}"
            )
        } else {
            format!("Create release tags on {main}.")
        });
        self.release_review(
            ui,
            p,
            refresh || previous != self.dashboard.view,
            flow,
            tickets,
        );
        ui.add_space(6.);
        ui.separator();
        self.dashboard.settings(ui, p);
    }

    fn release_review(
        &mut self,
        ui: &mut Ui,
        p: &Policy,
        refresh: bool,
        flow: bool,
        tickets: bool,
    ) {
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
                C::LIGHT_YELLOW,
                "Settings changed. Click Refresh to check the new release plan.",
            );
            return;
        }
        let Ok(info) = serde_json::from_str::<Value>(&self.output) else {
            if self.output.starts_with("Error:") {
                ui.colored_label(C::LIGHT_YELLOW, &self.output);
                ui.label("Resolve the problem, then click Refresh to try again.");
            } else {
                ui.colored_label(MINT, &self.output);
            }
            return;
        };
        if let Some(message) = info["pending_release"]["message"].as_str() {
            // This report has no version plan. The merged release comes first.
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.colored_label(C::LIGHT_YELLOW, "A merged release is waiting for its tag");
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
        panel().show(ui, |ui| {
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
                    egui::Stroke::new(1.6, MINT),
                );
                ui.label(R::new(tag).size(20.).strong());
                ui.colored_label(
                    if ready { MINT } else { C::LIGHT_YELLOW },
                    if !ready {
                        "Blocked"
                    } else {
                        match step {
                            Step::Tag => "Ready to tag",
                            Step::Prepare => "Ready to prepare",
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
                        .fill(MINT)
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
                        MINT,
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
                    ui.colored_label(C::LIGHT_YELLOW, stop.as_str().unwrap());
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
        if step == Step::Tag {
            ui.label(
                "Create a local Git tag. Packaging and GitHub publication are separate steps.",
            );
            if !d.approving && ui.add(primary(&format!("Release {tag}…"))).clicked() {
                d.approving = true;
            }
            if d.approving {
                ui.label(format!("Create local tag {tag} on {main}?"));
                ui.monospace(head);
                if ui.add(primary("Confirm local tag")).clicked() {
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
                    return;
                } else if ui.button("Cancel").clicked() {
                    d.approving = false;
                }
            }
        }
        if step == Step::Prepare {
            ui.label(
                "Preparation creates a release branch. Tagging and publishing are separate steps.",
            );
            if tickets {
                let previous = d.issue.clone();
                field(ui, "Release tracking issue number", &mut d.issue);
                if previous != d.issue {
                    d.approving = false;
                }
            }
            if p.github.as_ref().is_some_and(|g| g.link_branches) {
                if ui
                    .checkbox(&mut d.remote, "Also create a linked branch on GitHub")
                    .changed()
                {
                    d.approving = false;
                }
            } else {
                d.remote = false;
            }

            let issue = if tickets {
                d.issue.parse::<u64>().ok().filter(|n| *n > 0)
            } else {
                None
            };
            if tickets && issue.is_none() {
                ui.colored_label(
                    C::LIGHT_YELLOW,
                    "Enter the open release issue number to continue.",
                );
                return;
            }
            if !d.approving
                && ui
                    .add(primary(&format!("Prepare release {tag}…")))
                    .clicked()
            {
                d.approving = true;
            }
            if d.approving {
                let remote = d.remote;
                let location = if remote {
                    "locally and on GitHub"
                } else {
                    "locally"
                };
                ui.label(format!(
                    "Create and switch to the release branch for {tag} {location}?"
                ));
                ui.monospace(head);
                if ui
                    .add(primary(if remote {
                        "Confirm GitHub and local branch"
                    } else {
                        "Confirm local branch"
                    }))
                    .clicked()
                {
                    let head = head.to_owned();
                    let tag = tag.to_owned();
                    d.approving = false;
                    let reviewed_checkout = checkout.to_owned();
                    self.run(ui.ctx().clone(), move || {
                        ensure!(current()?==reviewed_checkout,"Checked-out branch changed. Refresh before preparing.");
                        let saved = reviewed_policy(&yaml)?;
                        let created = readiness::prepare(&saved, &tag, &head, issue, remote)?;
                        Ok(format!(
                            "Switched to {}. Merge into {} and develop using merge commits, then check out {} and refresh.",
                            created["branch"].as_str().unwrap(),saved.policy.branch.main,saved.policy.branch.main
                        ))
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
            dashboard: Dashboard::new(&p),
            ..Default::default()
        };
        editor.dashboard.snapshot = format!("Auto {yaml}");
        editor.output=json!({"head":"a".repeat(40),"branch":"develop","current":"1.0.0","tag":"v1.1.0","commits":[],"checks":[],"blockers":[],"ready":true,"milestone":{"title":"First milestone","total":2,"completed":2,"issues":[]}}).to_string();
        let ctx = egui::Context::default();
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

// readiness leaves out the version plan while a merged release has no tag.
#[test]
fn pending_release_report_is_shown() -> Result<()> {
    let mut p = Rules::parse(include_str!("../default.yaml"))?.policy;
    let mut editor = Editor {
        dashboard: Dashboard::new(&p),
        ..Default::default()
    };
    editor.dashboard.snapshot = format!("Auto {}", serde_yaml::to_string(&p)?);
    editor.output = json!({"branch":"develop","head":"a".repeat(40),"ready":false,"pending_release":{"tag":"v1.0.0","message":"Release v1.0.0 is untagged"},
        "blockers":["Release v1.0.0 is untagged"],"warnings":[],"tag":null,"next":null,"commits":[],"changelog":"","created":false,"checkout":"develop"}).to_string();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| editor.release(ui, &mut p));
    output.textures_delta.clear();
    assert!(editor.pending.is_none());
    Ok(())
}
