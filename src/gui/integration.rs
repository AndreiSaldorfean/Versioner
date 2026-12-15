use super::*;
use github::Close;

#[derive(Default)]
pub(super) struct Integration {
    pub milestone: String,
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
            card(ui).show(ui, |ui| settings_form(ui, settings));
        } else {
            ui.small("Work and Releases also run without issues. Enable a workflow under Git workflow to connect them.");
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
        if !self.output.is_empty() {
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
    ui.small("Save the policy, then use Work to start, open pull requests and sync. Find links and repair under All commands.");
}
