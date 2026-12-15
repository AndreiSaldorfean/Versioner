use super::*;
use github::Close;
use theme::{check, radio};

#[derive(Default)]
pub(super) struct Integration {
    pub milestone: String,
}

impl Editor {
    pub(super) fn integration(&mut self, ui: &mut Ui, p: &mut Policy) {
        let mut enabled = p.github.is_some();
        let changed = ui
            .add_enabled_ui(p.workflow.is_some(), |ui| {
                check(
                    ui,
                    &mut enabled,
                    "Connect branches and pull requests to issues",
                )
            })
            .inner
            .changed();
        if changed {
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
            settings_form(ui, settings);
        } else if p.workflow.is_some() {
            help(
                ui,
                "Every step also works without issues. Turning this on requires an issue for each branch.",
            );
        } else {
            help(
                ui,
                "Turn on pull request routes under Branches before connecting issues.",
            );
        }
        gap(ui);
        let busy = self.pending.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            if ui.add(secondary("Check GitHub connection")).clicked() {
                self.run(ui.ctx().clone(), || {
                    let repo = github::repo()?;
                    Ok(format!(
                        "Connected to {}. Its default branch is {}.",
                        repo["nameWithOwner"].as_str().unwrap_or("?"),
                        repo["defaultBranchRef"]["name"].as_str().unwrap_or("?")
                    ))
                });
            }
        });
        if !self.output.is_empty() {
            gap(ui);
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ScrollArea::vertical()
                    .id_salt("github-result")
                    .max_height(210.)
                    .show(ui, |ui| {
                        ui.label(&self.output);
                    });
            });
        }
        gap(ui);
        ui.collapsing("Draft or list issues", |ui| {
            gap(ui);
            self.issues(ui)
        });
    }
}

fn settings_form(ui: &mut Ui, settings: &mut github::Settings) {
    check(
        ui,
        &mut settings.link_branches,
        "Create linked branches on GitHub",
    );
    check(
        ui,
        &mut settings.reference_issue,
        "Add Refs #number to commits",
    );
    check(
        ui,
        &mut settings.require_milestone,
        "Require a milestone for new issues",
    );
    gap(ui);
    label(ui, "When to close an issue");
    for (mode, text) in [
        (
            Close::DevelopMerge,
            "After its work merges into the integration branch",
        ),
        (
            Close::MainMerge,
            "After its work merges into the release branch",
        ),
        (
            Close::Release,
            "After its work ships in a published release",
        ),
        (Close::Manual, "Never, close issues by hand"),
    ] {
        radio(ui, &mut settings.close_on, mode, text);
    }
    help(
        ui,
        "Versioner closes it when you sync the merged pull request.",
    );
}
