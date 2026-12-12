use super::*;
use policy::Strategy;

#[derive(Default)]
pub(super) struct Dashboard {
    checks: String,
    issue: String,
    here: bool,
    snapshot: String,
    approving: bool,
}
impl Dashboard {
    pub(super) fn new(p: &Policy) -> Self {
        Self {
            checks: p.release.required_checks.join(", "),
            ..Default::default()
        }
    }
}

impl Editor {
    pub(super) fn release(&mut self, ui: &mut Ui, p: &mut Policy) {
        let flow = p.workflow.as_ref().is_some_and(|w| w.gitflow);
        let tickets = p.workflow.as_ref().is_some_and(|w| w.tickets);
        let d = &mut self.dashboard;
        let config = &mut p.release;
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
            ui.small("Every issue must be complete. Keep the release tracking ticket outside this milestone.");
        } else {
            ui.small("Choose when to release. Each merged change contributes to one version bump.");
        }
        field(
            ui,
            "Required GitHub checks, separated by commas",
            &mut d.checks,
        );
        config.required_checks = d
            .checks
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        if config.required_checks.is_empty() {
            ui.small("No automated check required. Verify tests before approving.");
        }
        ui.collapsing("Version and changelog", |ui| {
            field(ui, "Initial version", &mut config.initial);
            field(ui, "Tag pattern", &mut config.tag_format);
            ui.checkbox(&mut config.changelog, "Include changes in tag notes");
        });
        if flow {
            ui.horizontal(|ui| {
                ui.label("Review");
                ui.selectable_value(&mut d.here, false, "Develop");
                ui.selectable_value(&mut d.here, true, "Current branch");
            });
        }
        let here = d.here || !flow;
        let yaml = serde_yaml::to_string(p).unwrap();
        let snapshot = format!("{here} {yaml}");
        let refresh = ui
            .add_enabled(self.pending.is_none(), primary("Refresh readiness"))
            .clicked();
        if refresh || (self.output.is_empty() && self.pending.is_none()) {
            d.snapshot = snapshot;
            d.approving = false;
            self.run(ui.ctx().clone(), move || {
                Ok(serde_json::to_string(&readiness::inspect(
                    &validate(&yaml)?,
                    here,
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
            ui.label("Settings changed. Refresh readiness to review this draft.");
            return;
        }
        let Ok(info) = serde_json::from_str::<Value>(&self.output) else {
            ui.label(&self.output);
            return;
        };
        let ready = info["ready"] == true;
        let head = info["head"].as_str().unwrap();
        let tag = info["tag"].as_str().unwrap_or("No pending tag");
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(R::new(info["current"].as_str().unwrap()).size(20.));
                let (rect, _) = ui.allocate_exact_size(egui::vec2(28., 24.), egui::Sense::hover());
                ui.painter().arrow(
                    rect.left_center(),
                    egui::vec2(26., 0.),
                    egui::Stroke::new(1.6, MINT),
                );
                ui.label(R::new(tag).size(20.).strong());
                ui.colored_label(
                    if ready { MINT } else { C::LIGHT_YELLOW },
                    if ready { "Ready for review" } else { "Blocked" },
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
            for stop in info["blockers"].as_array().unwrap() {
                ui.colored_label(C::LIGHT_YELLOW, stop.as_str().unwrap());
            }
            ui.collapsing("Changes and commit ID", |ui| {
                ui.monospace(head);
                for item in commits {
                    ui.label(item["title"].as_str().unwrap());
                }
            });
        });
        if ready && !here {
            if tickets {
                field(ui, "Release tracking issue number", &mut d.issue);
            }
            let issue = if tickets {
                d.issue.parse::<u64>().ok().filter(|n| *n > 0)
            } else {
                None
            };
            if ui
                .add_enabled(!tickets || issue.is_some(), primary("Prepare release…"))
                .clicked()
            {
                d.approving = true;
            }
            if d.approving {
                ui.label(format!("Create and switch to the local release branch for {tag} at {head}? Save and commit the reviewed policy first."));
                if ui.button("Approve local preparation").clicked() {
                    let head = head.to_owned();
                    let tag = tag.to_owned();
                    d.approving = false;
                    self.run(ui.ctx().clone(), move || {
                        let path = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?)
                            .join("versioner.yaml");
                        let saved = Rules::parse(&fs::read_to_string(path)?)?;
                        ensure!(
                            serde_yaml::to_string(&saved.policy)? == yaml,
                            "Save the reviewed policy first"
                        );
                        let created = readiness::prepare(&saved, &tag, &head, issue)?;
                        Ok(format!(
                            "Switched to {}. Reopen the editor to load the branch policy.",
                            created["branch"]
                        ))
                    });
                } else if ui.button("Cancel").clicked() {
                    d.approving = false;
                }
            }
        } else if ready {
            ui.label(if flow && info["branch"]!="main"{"This is a branch preview. Final releases are tagged on main."}else{"Review the commit ID and tag before using the release command. Nothing is published automatically."});
        }
    }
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
        editor.dashboard.snapshot = format!("false {yaml}");
        editor.output=json!({"head":"a".repeat(40),"branch":"develop","current":"1.0.0","tag":"v1.1.0","commits":[],"checks":[],"blockers":[],"ready":true,"milestone":{"title":"First milestone","total":2,"completed":2,"issues":[]}}).to_string();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| editor.release(ui, &mut p));
        output.textures_delta.clear();
        assert_eq!(yaml, serde_yaml::to_string(&p)?);
        assert!(editor.pending.is_none());
    }
    Ok(())
}
