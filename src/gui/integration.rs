use super::*;
use github::Close;

#[derive(Default)]
pub(super) struct Integration {
    number: String,
    pr: String,
    tag: String,
    pub milestone: String,
    confirm: Option<Vec<String>>,
}

impl Editor {
    pub(super) fn integration(&mut self, ui: &mut Ui, p: &mut Policy) {
        let mut enabled = p.github.is_some();
        if ui
            .add_enabled(
                p.workflow.is_some(),
                egui::Checkbox::new(&mut enabled, "Connect GitHub issue workflow"),
            )
            .changed()
        {
            p.github = enabled.then(github::Settings::default);
            if enabled
                && let Some(w) = &mut p.workflow
                && !w.tickets
            {
                w.tickets = true;
                p.branch.format = p
                    .branch
                    .format
                    .replace("{description}", "{issue}-{description}");
            }
        }
        if let Some(settings) = &mut p.github {
            panel().show(ui, |ui| settings_form(ui, settings));
        } else {
            ui.small("Enable a workflow under Git workflow to use branch and PR tools. Issue lookup works independently.");
        }
        let busy = self.pending.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            if ui.button("Check GitHub connection").clicked() {
                self.run(ui.ctx().clone(), || {
                    let repo = github::repo()?;
                    Ok(format!(
                        "{}   /   default branch {}",
                        repo["nameWithOwner"].as_str().unwrap_or("?"),
                        repo["defaultBranchRef"]["name"].as_str().unwrap_or("?")
                    ))
                });
            }
        });
        let mut action = None;
        let d = &mut self.integration;
        ui.add_enabled_ui(!busy, |ui| {
            action = d.actions(ui, p);
        });
        if let Some(args) = action {
            let yaml = serde_yaml::to_string(p).unwrap();
            self.run(ui.ctx().clone(), move || {
                if args[0] != "links" || args.len() > 2 {
                    let path = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?)
                        .join("versioner.yaml");
                    let saved = Rules::parse(&fs::read_to_string(path)?)?;
                    ensure!(
                        serde_yaml::to_string(&saved.policy)? == yaml,
                        "Save the reviewed policy first"
                    );
                }
                let command =
                    Cli::try_parse_from(std::iter::once("versioner".to_string()).chain(args))?;
                let result = run(command.command, true)?;
                if result["linked_prs"].is_array() {
                    let branches = result["branches"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ");
                    let prs = result["linked_prs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|v| v["url"].as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Ok(format!(
                        "{}\nLinked branches  {}\nClosing PRs  {}\n{}",
                        result["url"].as_str().unwrap_or_default(),
                        if branches.is_empty() {
                            "None"
                        } else {
                            &branches
                        },
                        if prs.is_empty() { "None" } else { &prs },
                        result["repair"].as_str().unwrap_or_default()
                    ));
                }
                Ok(serde_json::to_string_pretty(&result)?)
            });
        }
        if !self.output.is_empty() {
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ScrollArea::vertical()
                    .id_salt("github-result")
                    .max_height(210.)
                    .show(ui, |ui| {
                        ui.label(&self.output);
                    });
            });
        }
        ui.separator();
        ui.collapsing("Draft or list issues", |ui| self.issues(ui));
    }
}

fn settings_form(ui: &mut Ui, settings: &mut github::Settings) {
    ui.set_width(ui.available_width());
    ui.checkbox(
        &mut settings.link_branches,
        "Create linked branches on GitHub",
    );
    ui.checkbox(&mut settings.reference_issue, "Add Refs #number to commits");
    ui.checkbox(
        &mut settings.require_milestone,
        "Require milestone assignment",
    );
    ui.label("Close issue when syncing a merged PR");
    ui.horizontal_wrapped(|ui| {
        for (mode, label) in [
            (Close::DevelopMerge, "Integration merge"),
            (Close::MainMerge, "Main merge"),
            (Close::Release, "Published"),
            (Close::Manual, "Manual"),
        ] {
            ui.selectable_value(&mut settings.close_on, mode, label);
        }
    });
    ui.small("Save the policy before using the actions below. Sync verifies GitHub before closing an issue.");
}

impl Integration {
    fn actions(&mut self, ui: &mut Ui, p: &Policy) -> Option<Vec<String>> {
        let mut action = None;
        let enabled = p.github.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.label("Issue #");
            ui.add(egui::TextEdit::singleline(&mut self.number).desired_width(68.));
            if let Ok(n) = self.number.parse::<u64>() {
                if ui.button("Inspect links").clicked() {
                    action = Some(vec!["links".into(), n.to_string()]);
                }
                if enabled && ui.button("Preview start").clicked() {
                    action = Some(vec!["start".into(), n.to_string()]);
                }
                if enabled && ui.button("Start…").clicked() {
                    self.confirm = Some(vec!["start".into(), n.to_string(), "--apply".into()]);
                }
                if p.github.as_ref().is_some_and(|g| g.link_branches)
                    && ui.button("Repair link…").clicked()
                {
                    self.confirm = Some(vec!["links".into(), n.to_string(), "--repair".into()]);
                }
            }
        });
        if let Some(settings) = &p.github {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Preview PR").clicked() {
                    action = Some(vec!["finish".into()]);
                }
                if ui.button("Open PR…").clicked() {
                    self.confirm = Some(vec!["finish".into(), "--create".into()]);
                }
            });
            if settings.close_on != Close::Manual {
                ui.horizontal_wrapped(|ui| {
                    ui.label("PR #");
                    ui.add(egui::TextEdit::singleline(&mut self.pr).desired_width(64.));
                    let mut args = vec!["sync".into(), self.pr.clone()];
                    if settings.close_on == Close::Release {
                        ui.label("Tag");
                        ui.add(egui::TextEdit::singleline(&mut self.tag).desired_width(80.));
                        args.extend(["--release".into(), self.tag.clone()]);
                    }
                    if self.pr.parse::<u64>().is_ok() {
                        if ui.button("Check closure").clicked() {
                            action = Some(args.clone());
                        }
                        if ui.button("Sync…").clicked() {
                            args.push("--apply".into());
                            self.confirm = Some(args);
                        }
                    }
                });
            }
        }
        if let Some(args) = self.confirm.clone() {
            ui.monospace(format!("versioner {}", args.join(" ")));
            ui.label(
                "This can create or update GitHub data and change the local checkout. Continue?",
            );
            ui.horizontal(|ui| {
                if ui.button("Confirm").clicked() {
                    action = Some(args);
                    self.confirm = None;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm = None;
                }
            });
        }
        action
    }
}
