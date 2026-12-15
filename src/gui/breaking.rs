//! What the next release breaks, and what users will read about it.
use super::map::Stop;
use super::plan::{Plan, Press};
use super::work::text;
use super::*;
use policy::Bump;

pub(super) fn breaks(commit: &Value) -> bool {
    commit["bump"] == "major"
}
/// Whether the author wrote down what users must change.
pub(super) fn noted(commit: &Value) -> bool {
    commit["breaking"].as_array().is_some_and(|b| !b.is_empty())
}

/// The version without the breaking changes, or None if nothing else moves it.
fn without(commits: &[Value], current: &semver::Version) -> Option<semver::Version> {
    let bump = commits
        .iter()
        .filter(|c| !breaks(c))
        .filter_map(|c| serde_json::from_value::<Bump>(c["bump"].clone()).ok())
        .max()
        .unwrap_or(Bump::None);
    (bump > Bump::None)
        .then(|| crate::next_version(current, bump).ok())
        .flatten()
}

impl Editor {
    /// The commits to review. The map knows them before the report arrives.
    fn unreleased(&self) -> &[Value] {
        self.report()
            .and_then(|r| r["commits"].as_array())
            .unwrap_or(&self.map.shown.commits)
    }

    pub(super) fn breaking_plan(&self, ui: &Ui, p: &Policy) -> Plan {
        let gitflow = self.map.shown.facts.gitflow;
        let (color, action, stop) = if gitflow {
            (colors(ui).release, "Go to Start release", Stop::Release)
        } else {
            (colors(ui).main, "Go to Tag", Stop::Tag)
        };
        let mut plan = Plan::new("breaking", color, action);
        plan.heading = "What users will read";
        plan.press = Press::Go(stop);
        plan.check = false;
        let notes = self
            .report()
            .map(|r| text(r, "changelog"))
            .unwrap_or_default();
        let line = if !p.release.changelog {
            "The changelog is turned off under Rules, so this release has no notes."
        } else if !notes.is_empty() {
            plan.notes = notes.into();
            "These notes go into CHANGELOG.md, the release pull requests and the GitHub release."
        } else if self.report().is_some() {
            "The notes appear here once nothing else holds the release back."
        } else {
            "Writing the notes…"
        };
        plan.group("Release notes", vec![line.into()]);
        plan
    }

    pub(super) fn breaking_form(&mut self, ui: &mut Ui) {
        let c = colors(ui);
        let s = &self.map.shown;
        let all = self.unreleased().to_vec();
        let list: Vec<_> = all.iter().filter(|c| breaks(c)).cloned().collect();
        let last = s.last_tag.as_deref().unwrap_or("the start");
        let verb = if list.len() == 1 { "needs" } else { "need" };
        let mut line = format!(
            "{} of {} changes since {last} {verb} users to change something.",
            list.len(),
            all.len()
        );
        match s.current.as_ref().and_then(|v| without(&all, v)) {
            Some(version) => {
                line.push_str(&format!(" Without them, this release would be {version}."))
            }
            None => line.push_str(" Nothing else moves the version."),
        }
        ui.scope(|ui| {
            ui.set_max_width(640.);
            ui.label(R::new(line).color(c.muted));
        });
        gap(ui);
        let rule = |ui: &mut Ui| {
            ui.add(egui::Separator::default().spacing(20.));
        };
        rule(ui);
        for commit in &list {
            let title = text(commit, "title");
            let subject = match &self.rules {
                Some(Ok(rules)) => rules.header_subject(title).unwrap_or(title),
                _ => title,
            }
            .to_owned();
            ui.label(R::new(&subject).font(theme::extrabold(20.)));
            ui.add_space(4.);
            if noted(commit) {
                for note in work::names(&commit["breaking"]) {
                    ui.add(egui::Label::new(note).wrap());
                }
            } else {
                let text = "Users will see the title and nothing about what to change. This commit is already merged, so add the note in a new docs change.";
                let mut write = false;
                theme::notice(ui, c.release, "No upgrade note.", text, |ui| {
                    write = ui.add(secondary("Write the note")).clicked();
                });
                if write {
                    self.work
                        .suggest(&format!("Explain how to upgrade: {subject}"));
                    self.open(Stop::Start);
                    return;
                }
            }
            ui.add_space(6.);
            ui.add(egui::Label::new(R::new(title).font(theme::mono(14.)).color(c.muted)).wrap());
            rule(ui);
        }
    }
}

#[test]
fn the_smaller_version_ignores_breaking_changes() {
    let commits = |bumps: &[&str]| -> Vec<Value> {
        bumps
            .iter()
            .map(|b| json!({"bump":b,"breaking":[]}))
            .collect()
    };
    let current = semver::Version::new(1, 2, 0);
    let next = |bumps: &[&str]| without(&commits(bumps), &current).map(|v| v.to_string());
    assert_eq!(next(&["major", "minor", "patch"]).unwrap(), "1.3.0");
    assert_eq!(next(&["major", "patch"]).unwrap(), "1.2.1");
    assert_eq!(next(&["major", "none"]), None);
    assert!(!noted(&commits(&["major"])[0]));
    assert!(noted(
        &json!({"bump":"major","breaking":["Call open() first"]})
    ));
}
