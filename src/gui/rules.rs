//! Editing versioner.yaml: the six sections and the bar that saves them.
use super::*;
use policy::Bump;
use std::collections::BTreeMap;
use theme::{check, choice, title};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Rule {
    #[default]
    Branches,
    Commits,
    Issues,
    Releases,
    Files,
    Guide,
}
const SECTIONS: [(Rule, &str); 6] = [
    (Rule::Branches, "Branches"),
    (Rule::Commits, "Commits"),
    (Rule::Issues, "GitHub issues"),
    (Rule::Releases, "Releases"),
    (Rule::Files, "Release files"),
    (Rule::Guide, "Agent guide"),
];
/// Forms stay readable on wide windows.
const FORM: f32 = 560.;
/// The bar lists this many changed settings, then counts the rest.
const LISTED: usize = 4;

/// Every setting with its value, so two policies can be compared by name.
fn settings(value: &Value, path: &str, all: &mut BTreeMap<String, String>) {
    let text = match value {
        Value::Null => return,
        Value::Object(map) => {
            for (key, value) in map {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                // Gitflow routes follow from the release branch.
                if path != "workflow.routes" {
                    settings(value, &path, all);
                }
            }
            return;
        }
        Value::Array(list) if list.is_empty() => "empty".into(),
        Value::Array(list) => list
            .iter()
            .map(|v| v.as_str().map_or_else(|| v.to_string(), String::from))
            .collect::<Vec<_>>()
            .join(", "),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    all.insert(path.into(), text);
}

fn changes(before: &Value, after: &Value) -> Vec<String> {
    let (mut old, mut new) = (BTreeMap::new(), BTreeMap::new());
    settings(before, "", &mut old);
    settings(after, "", &mut new);
    let names: std::collections::BTreeSet<_> = old.keys().chain(new.keys()).collect();
    names
        .into_iter()
        .filter_map(|name| match (old.get(name), new.get(name)) {
            (Some(a), Some(b)) if a == b => None,
            (Some(a), Some(b)) => Some(format!("{name}: {a} to {b}")),
            (None, Some(b)) => Some(format!("{name}: set to {b}")),
            _ => Some(format!("{name}: removed")),
        })
        .collect()
}

impl App {
    pub(super) fn rules(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let c = colors(ui);
        let list = if self.editor.unsaved {
            let saved = serde_yaml::from_str(&self.saved_policy).unwrap_or_default();
            changes(&saved, &serde_json::to_value(&self.policy).unwrap())
        } else {
            vec![]
        };
        let lines = list.len().min(LISTED) + usize::from(list.len() > LISTED);
        let height = if list.is_empty() {
            76.
        } else {
            76. + 22. * lines as f32
        };
        let (top, bar) = rect.split_top_bottom_at_y(rect.bottom() - height);
        let (side, content) = top.split_left_right_at_x(top.left() + 204.);
        let e = &mut self.editor;
        let idle = e.pending.is_none();
        theme::region(
            ui,
            "rule sections",
            side,
            c.ground,
            egui::Margin {
                left: 16,
                right: 0,
                top: 22,
                bottom: 0,
            },
            |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for (rule, name) in SECTIONS {
                    let here = e.rule == rule;
                    let font = if here {
                        theme::semibold(16.)
                    } else {
                        theme::regular(16.)
                    };
                    let size = egui::vec2(ui.available_width(), 44.);
                    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, idle, here, name)
                    });
                    if here || response.hovered() {
                        ui.painter().rect_filled(rect, 4, c.surface);
                    }
                    ui.painter().text(
                        egui::pos2(rect.left() + 12., rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        name,
                        font,
                        c.ink,
                    );
                    if response.clicked() && idle {
                        e.rule = rule;
                        e.output.clear();
                        e.confirm = false;
                    }
                }
            },
        );
        let p = &mut self.policy;
        theme::region(
            ui,
            "rule form",
            content,
            c.ground,
            egui::Margin {
                left: 24,
                right: 12,
                top: 0,
                bottom: 0,
            },
            |ui| {
                ScrollArea::vertical()
                    .id_salt(e.rule as usize)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        Frame::new()
                            .inner_margin(egui::Margin {
                                left: 6,
                                right: 16,
                                top: 24,
                                bottom: 24,
                            })
                            .show(ui, |ui| {
                                title(ui, SECTIONS[e.rule as usize].1);
                                gap(ui);
                                if e.rule != Rule::Commits {
                                    ui.set_max_width(FORM + 80.);
                                }
                                match e.rule {
                                    Rule::Branches => e.branches(ui, p),
                                    Rule::Commits => e.commits(ui, p),
                                    Rule::Issues => e.integration(ui, p),
                                    Rule::Releases => e.dashboard.settings(ui, p),
                                    Rule::Files => e.packaging.show(ui, p),
                                    Rule::Guide => e.guide(ui, p),
                                }
                            });
                    });
            },
        );
        self.change_bar(ui, bar, &list);
        theme::focus_ring(ui, &[side, content, bar]);
        self.view_yaml(ui);
    }

    fn change_bar(&mut self, ui: &mut Ui, bar: egui::Rect, list: &[String]) {
        let c = colors(ui);
        let error = self.editor.rules.as_ref().and_then(|r| r.as_ref().err());
        let (error, unsaved) = (error.cloned(), !list.is_empty() || self.editor.unsaved);
        let (text, buttons) = bar.split_left_right_at_x(bar.right() - 480.);
        theme::region(
            ui,
            "changes",
            text,
            c.surface,
            egui::Margin {
                left: 28,
                right: 8,
                top: 12,
                bottom: 8,
            },
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                if !unsaved {
                    label(ui, "No changes to versioner.yaml");
                    let note = match (&error, self.editor.notice.is_empty()) {
                        (Some(error), _) => error.as_str(),
                        (None, true) => "Changes you make are listed here before you save them.",
                        (None, false) => &self.editor.notice,
                    };
                    help(ui, note);
                    return;
                }
                let count = list.len();
                let s = if count == 1 { "" } else { "s" };
                label(ui, &format!("{count} change{s} to versioner.yaml"));
                for line in list.iter().take(LISTED) {
                    ui.add(egui::Label::new(R::new(line).font(theme::mono(14.))).truncate())
                        .on_hover_text(line);
                }
                if count > LISTED {
                    help(ui, &format!("and {} more", count - LISTED));
                }
                let problem = error.as_deref().unwrap_or(&self.editor.notice);
                if problem.is_empty() {
                    help(ui, "Saving rewrites the file, so comments in it are lost.");
                } else {
                    let text = R::new(problem).font(theme::regular(15.)).color(c.hotfix);
                    ui.add(egui::Label::new(text).truncate())
                        .on_hover_text(problem);
                }
            },
        );
        theme::region(
            ui,
            "save",
            buttons,
            c.surface,
            egui::Margin::symmetric(28, 0),
            |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let save_button = primary(ui, "Save rules");
                    if ui
                        .add_enabled(unsaved && error.is_none(), save_button)
                        .clicked()
                    {
                        self.save();
                    }
                    if ui.add_enabled(unsaved, secondary("Discard")).clicked()
                        && let Ok(saved) = Rules::parse(&self.original)
                    {
                        self.editor.show_policy(&saved.policy);
                        self.editor.notice.clear();
                        self.policy = saved.policy;
                    }
                    if ui.add(secondary("View versioner.yaml")).clicked() {
                        self.editor.show_yaml = true;
                    }
                });
            },
        );
        ui.painter()
            .hline(bar.x_range(), bar.top(), egui::Stroke::new(1., c.line));
    }

    fn save(&mut self) {
        let yaml = serde_yaml::to_string(&self.policy).unwrap();
        self.editor.notice = match save(&self.path, &self.original, &yaml) {
            Ok(()) => {
                self.saved_policy = yaml.clone();
                self.original = yaml;
                self.editor.saved();
                "Saved. Commit versioner.yaml so the rules apply to everyone.".into()
            }
            Err(err) => err.to_string(),
        };
    }

    fn view_yaml(&mut self, ui: &mut Ui) {
        if !self.editor.show_yaml {
            return;
        }
        let frame = card(ui).inner_margin(24);
        let modal = egui::Modal::new(egui::Id::unique("yaml")).frame(frame);
        let response = modal.show(ui.ctx(), |ui| {
            ui.set_width(620.);
            ui.label(R::new("versioner.yaml").font(theme::extrabold(20.)));
            gap(ui);
            ScrollArea::both().max_height(420.).show(ui, |ui| {
                ui.add(
                    egui::Label::new(R::new(&self.editor.policy_yaml).monospace())
                        .extend()
                        .selectable(true),
                );
            });
            gap(ui);
            ui.horizontal(|ui| {
                if ui.add(secondary("Copy")).clicked() {
                    ui.ctx().copy_text(self.editor.policy_yaml.clone());
                }
                ui.add(secondary("Close")).clicked()
            })
            .inner
        });
        if response.inner || response.should_close() {
            self.editor.show_yaml = false;
        }
    }
}

impl Editor {
    /// Text fields that mirror values in the policy.
    pub(super) fn show_policy(&mut self, p: &Policy) {
        self.scopes = p.commit.scopes.join(", ");
        self.limit = p.commit.max_subject_length.to_string();
        self.dashboard.show_policy(p);
    }

    fn branches(&mut self, ui: &mut Ui, p: &mut Policy) {
        let mut enabled = p.workflow.is_some();
        if check(ui, &mut enabled, "Enforce pull request routes").changed() {
            if enabled {
                p.branch.direct_commits = false;
                p.workflow = Some(Workflow {
                    gitflow: false,
                    routes: None,
                    integration: None,
                    tickets: false,
                    merge: Method::Squash,
                })
            } else {
                p.github = None;
                p.workflow = None;
                p.branch.format = p.branch.format.replace("{issue}-", "");
            }
        }
        let Some(w) = &mut p.workflow else {
            gap(ui);
            field(ui, "Release branch", &mut p.branch.main);
            gap(ui);
            field(ui, "Branch pattern", &mut p.branch.format);
            gap(ui);
            check(
                ui,
                &mut p.branch.direct_commits,
                "Allow direct commits on the release branch",
            );
            return;
        };
        if check(
            ui,
            &mut w.gitflow,
            "Gitflow, with a develop branch, release branches and hotfixes",
        )
        .changed()
        {
            w.routes = w.gitflow.then(|| gitflow::routes(&p.branch.main));
            if w.gitflow {
                w.integration = Some("develop".into());
                w.merge = Method::Merge;
            }
        }
        if check(ui, &mut w.tickets, "Require an open GitHub issue").changed() && !w.gitflow {
            p.branch.format = if w.tickets {
                "{type}/{issue}-{description}"
            } else {
                "{type}/{description}"
            }
            .into();
        }
        if !w.tickets {
            p.github = None;
        }
        gap(ui);
        field(ui, "Release branch", &mut p.branch.main);
        if w.gitflow {
            w.routes = Some(gitflow::routes(&p.branch.main));
            p.branch.format = if w.tickets {
                "{type}/{issue}-{description}"
            } else {
                "{type}/{description}"
            }
            .into();
            gap(ui);
            label(ui, "Routes");
            for (kind, what) in [
                ("feature", "Features"),
                ("release", "Releases"),
                ("hotfix", "Hotfixes"),
            ] {
                let path = gitflow::path(&p.branch.main, &format!("{kind}/")).unwrap();
                ui.label(format!(
                    "{what} start from {} and merge into {}.",
                    path.origin,
                    path.destinations.join(" and ")
                ));
            }
            gap(ui);
            help(
                ui,
                "Local checks need the commit-msg hook. Protect both long-lived branches on GitHub.",
            );
            return;
        }
        gap(ui);
        let mut dev = w.integration.is_some();
        if check(ui, &mut dev, "Route work through an integration branch").changed() {
            w.integration = dev.then(|| "dev".into());
        }
        if let Some(name) = &mut w.integration {
            gap(ui);
            field(ui, "Integration branch", name);
        }
        gap(ui);
        field(ui, "Work branch pattern", &mut p.branch.format);
        gap(ui);
        choice(
            ui,
            "How work pull requests merge",
            220.,
            &mut w.merge,
            &[
                (Method::Squash, "Squash".into(), true),
                (Method::Merge, "Merge commit".into(), true),
                (Method::Rebase, "Rebase".into(), true),
            ],
        );
        gap(ui);
        help(
            ui,
            "Local checks need the commit-msg hook. Protect these branches on GitHub separately.",
        );
    }

    fn commits(&mut self, ui: &mut Ui, p: &mut Policy) {
        let initial = p.release.initial.clone();
        let c = &mut p.commit;
        self.board(ui, &mut c.types, &initial);
        gap(ui);
        ui.scope(|ui| {
            ui.set_max_width(FORM);
            self.commit_rules(ui, c);
        });
    }

    fn commit_rules(&mut self, ui: &mut Ui, c: &mut policy::Commit) {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 130.).max(100.);
            let name = ui.add_sized(
                [width, 44.],
                theme::edit(&mut self.kind).hint_text("Name of a new type"),
            );
            name.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Name of a new type")
            });
            let new = self.kind.trim();
            let ok = !new.is_empty() && !c.types.contains_key(new);
            if ui.add_enabled(ok, secondary("Add type")).clicked() {
                self.picked = new.to_owned();
                c.types.insert(new.to_owned(), Bump::None);
                self.kind.clear();
            }
        });
        gap(ui);
        field(ui, "Header pattern", &mut c.format);
        let kind = if c.types.contains_key("feat") {
            "feat"
        } else {
            c.types.keys().next().map_or("type", String::as_str)
        };
        let example = c
            .format
            .replace("{type}", kind)
            .replace("{scope}", c.scopes.first().map_or("scope", String::as_str))
            .replace("{subject}", "Show release history");
        help(ui, &format!("Example: {example}"));
        gap(ui);
        field(ui, "Scopes", &mut self.scopes);
        help(ui, "Separate them with commas.");
        c.scopes = self
            .scopes
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        gap(ui);
        field(ui, "Longest subject", &mut self.limit);
        help(ui, "In characters.");
        // Zero is invalid, so a half-typed number cannot be saved.
        c.max_subject_length = self.limit.trim().parse().unwrap_or(0);
        gap(ui);
        choice(
            ui,
            "Message body",
            FORM,
            &mut c.body,
            &[
                (Body::Required, "required".into(), true),
                (Body::Optional, "optional".into(), true),
                (Body::Forbidden, "forbidden".into(), true),
            ],
        );
        help(ui, "Where the author explains why.");
        gap(ui);
        check(
            ui,
            &mut c.lowercase_subject,
            "Reject subjects that start with a capital",
        );
        check(
            ui,
            &mut c.no_trailing_period,
            "Reject subjects that end with a period",
        );
    }

    /// Commit types in the column of the version part they raise.
    fn board(&mut self, ui: &mut Ui, types: &mut BTreeMap<String, Bump>, initial: &str) {
        let c = colors(ui);
        if !types.contains_key(&self.picked) {
            self.picked.clear();
        }
        label(ui, "How each type moves the version");
        ui.horizontal(|ui| {
            ui.set_min_height(32.);
            if self.picked.is_empty() {
                help(ui, "Select a type to move or remove it.");
            } else {
                help(ui, &format!("Choose where {} belongs.", self.picked));
                let remove = format!("Remove {}", self.picked);
                if theme::link(ui, &remove).clicked() && types.len() > 1 {
                    types.remove(&self.picked);
                    self.picked.clear();
                }
            }
        });
        let base = if self.version.is_empty() {
            initial
        } else {
            &self.version
        };
        let base = policy::stable(base).unwrap_or(semver::Version::new(1, 0, 0));
        let width = (ui.available_width() - 36.) / 4.;
        let columns = [
            (Bump::Major, "Major"),
            (Bump::Minor, "Minor"),
            (Bump::Patch, "Patch"),
            (Bump::None, "No change"),
        ];
        let rows = columns
            .iter()
            .map(|(bump, _)| types.values().filter(|b| *b == bump).count())
            .max()
            .unwrap_or(0);
        let height = 76. + 48. * (rows + 1) as f32;
        let mut moved = None;
        ui.horizontal_top(|ui| {
            for (bump, name) in columns {
                card(ui).inner_margin(12).show(ui, |ui| {
                    ui.set_width(width - 26.);
                    ui.vertical(|ui| {
                        ui.set_min_height(height - 26.);
                        ui.set_width(width - 26.);
                        ui.spacing_mut().item_spacing.y = 6.;
                        label(ui, name);
                        let next = crate::next_version(&base, bump).unwrap_or(base.clone());
                        let example = if bump == Bump::None {
                            format!("stays {base}")
                        } else {
                            format!("{base} to {next}")
                        };
                        ui.label(R::new(example).font(theme::mono(14.)).color(c.muted));
                        for (kind, _) in types.iter().filter(|(_, b)| **b == bump) {
                            let on = *kind == self.picked;
                            let text =
                                R::new(kind)
                                    .monospace()
                                    .color(if on { c.on } else { c.ink });
                            let mut button = Button::new(text)
                                .truncate()
                                .min_size(egui::vec2(ui.available_width(), 40.));
                            if on {
                                button = button.fill(c.ink);
                            }
                            if ui.add(button).clicked() {
                                self.picked = if on { String::new() } else { kind.clone() };
                            }
                        }
                        if types.get(&self.picked).is_some_and(|b| *b != bump) {
                            let text = format!("Move {} here", self.picked);
                            let size = egui::vec2(ui.available_width(), 40.);
                            let button = Button::new(text)
                                .truncate()
                                .stroke(egui::Stroke::NONE)
                                .min_size(size);
                            let response = ui.add(button);
                            dashed(ui, response.rect);
                            if response.clicked() {
                                moved = Some(bump);
                            }
                        }
                    });
                });
            }
        });
        if let Some(bump) = moved {
            types.insert(self.picked.clone(), bump);
        }
    }

    pub(super) fn issues(&mut self, ui: &mut Ui) {
        field(ui, "Action title", &mut self.title);
        gap(ui);
        field(ui, "Goal", &mut self.goal);
        gap(ui);
        field(ui, "Acceptance criteria", &mut self.criteria);
        gap(ui);
        field(
            ui,
            "Milestone number (optional)",
            &mut self.integration.milestone,
        );
        let milestone = if self.integration.milestone.is_empty() {
            None
        } else if let Ok(id) = self.integration.milestone.parse::<u64>() {
            Some(id)
        } else {
            ui.label("Enter a milestone number");
            return;
        };
        let ticket = workflow::Ticket {
            title: Some(self.title.clone()),
            goal: Some(self.goal.clone()),
            acceptance: Some(self.criteria.clone()),
            milestone,
            create: false,
        };
        let draft = ticket.run();
        if let Ok(d) = &draft {
            card(ui).show(ui, |ui| ui.monospace(d["body"].as_str().unwrap()));
        } else {
            help(ui, "Use at least two words for each field.");
        }
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            gap(ui);
            if ui
                .add_enabled(draft.is_ok(), primary(ui, "Create issue…"))
                .clicked()
            {
                self.confirm = true;
            }
            if self.confirm {
                ui.label("Post the displayed issue to the current gh repository?");
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(draft.is_ok(), secondary("Post to GitHub"))
                        .clicked()
                    {
                        let t = workflow::Ticket {
                            title: Some(self.title.clone()),
                            goal: Some(self.goal.clone()),
                            acceptance: Some(self.criteria.clone()),
                            milestone,
                            create: true,
                        };
                        self.run(ui.ctx().clone(), move || {
                            Ok(t.run()?["url"].as_str().unwrap().into())
                        });
                        self.confirm = false;
                    }
                    if ui.add(secondary("Cancel")).clicked() {
                        self.confirm = false;
                    }
                });
            }
            if ui.add(secondary("Load open issues")).clicked() {
                self.run(ui.ctx().clone(), || {
                    let list = workflow::gh(&[
                        "issue",
                        "list",
                        "--state",
                        "open",
                        "--json",
                        "number,title",
                        "--jq",
                        ".[] | \"#\\(.number)  \\(.title)\"",
                    ])?;
                    Ok(if list.is_empty() {
                        "No open issues".into()
                    } else {
                        list
                    })
                });
            }
        });
    }
    fn guide(&mut self, ui: &mut Ui, p: &Policy) {
        ui.label(
            "Generate instructions for AGENTS.md. These options apply to the copied text only.",
        );
        check(ui, &mut self.check_tests, "Require tests before a release");
        check(ui, &mut self.review, "Ask before publishing");
        let mut guide = String::from("Read `versioner policy --json` before editing.\n");
        if p.workflow.as_ref().is_some_and(|w| w.tickets) {
            guide += "Verify the open issue and its acceptance criteria before working.\n";
        }
        let start = if p.workflow.as_ref().is_some_and(|w| w.tickets) {
            "versioner start ISSUE"
        } else {
            "versioner start --title TITLE"
        };
        guide += &format!(
            "Commands preview by default. After approval add --apply. Start with `{start}`. Check staged work with `versioner commit --dry-run -m MESSAGE` before committing. Open pull requests with `versioner finish` and update local branches with `versioner sync` after merging.\n"
        );
        guide += "Mark breaking changes with a `BREAKING CHANGE: description` footer. Release notes show the description.\n";
        if p.github.is_some() {
            guide += "Inspect `versioner links ISSUE` and run `versioner sync PR` after merging. Obtain permission before --apply.\n";
        }
        if p.workflow.as_ref().is_some_and(|w| w.gitflow) {
            guide += &format!(
                "Gitflow: feature and release start from develop, hotfix from {0}. Use X.Y.Z for release descriptions. Merge features into develop. Merge release and hotfix branches into {0} and develop before tagging {0}. Use merge commits.\n",
                p.branch.main
            );
        }
        if p.workflow.is_some() {
            guide += "Check `versioner route --json` before opening a PR.\n";
        }
        if p.workflow.as_ref().is_some_and(|w| w.gitflow) {
            guide += "Release with `versioner release start`, `versioner release pr`, then after merging `versioner release tag`. Hotfixes are patch-only and also use release tag.\n";
        }
        guide += "Use `versioner readiness --json` to review the next release. Obtain approval for the exact tag and commit before preparation. Run `versioner readiness --current --json` on the release target before tagging.\n";
        if p.release.assets.is_some() {
            guide += "Preview tagged assets with `versioner assets --tag TAG --json`. Review the commands and scripts before executing trusted code. After approval, repeat with `--build --head SHA --output NEW_DIRECTORY`. Only attach the returned outputs after all checks pass and the user approves upload.\n";
        }
        if self.check_tests {
            guide += "Run the repository test suite before release.\n";
        }
        if self.review {
            guide += "Get user approval before creating tags, pushing or publishing.\n";
        }
        gap(ui);
        card(ui).show(ui, |ui| {
            ui.label(&guide);
        });
        gap(ui);
        if ui.add(primary(ui, "Copy instructions")).clicked() {
            ui.ctx().copy_text(guide);
        }
    }
}

fn dashed(ui: &Ui, rect: egui::Rect) {
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    let stroke = egui::Stroke::new(1., colors(ui).edge);
    ui.painter()
        .extend(egui::Shape::dashed_line(&corners, stroke, 4., 3.));
}

#[test]
fn changes_name_the_setting() -> Result<()> {
    let mut p = Rules::parse(include_str!("../default.yaml"))?.policy;
    let before = serde_json::to_value(&p)?;
    assert!(changes(&before, &before).is_empty());
    p.commit.types.insert("perf".into(), Bump::Minor);
    p.commit.types.insert("wip".into(), Bump::None);
    p.commit.types.remove("ci");
    p.branch.main = "trunk".into();
    p.workflow.as_mut().unwrap().routes = Some(gitflow::routes("trunk"));
    assert_eq!(
        changes(&before, &serde_json::to_value(&p)?),
        [
            "branch.main: main to trunk",
            "commit.types.ci: removed",
            "commit.types.perf: patch to minor",
            "commit.types.wip: set to none",
        ]
    );
    Ok(())
}
