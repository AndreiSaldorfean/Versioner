//! Forms for every CLI command, generated from the CLI definition itself.
use super::runner::Request;
use super::*;
use clap::{Arg, CommandFactory};
use std::collections::BTreeMap;

/// The window replaces these, or they need a terminal.
const LEFT_OUT: [&str; 3] = ["init", "configure", "gui"];
/// Commands that act without a separate approval flag.
const ALWAYS_ACT: [&str; 3] = ["prepare", "candidate", "hook"];
/// Flags that make a command act.
const ACTING: [&str; 4] = ["apply", "create", "build", "repair"];
/// Options that are only valid together with an acting flag.
const DEPENDENT: [(&str, &[&str]); 3] = [
    ("apply", &["allow_build"]),
    ("create", &["remote"]),
    ("build", &["head", "output"]),
];

#[derive(Default)]
pub(super) struct Commands {
    selected: String,
    search: String,
    values: BTreeMap<String, String>,
    stdin: String,
}

impl Commands {
    pub fn open(&mut self, name: &str) {
        self.selected = name.into();
        self.stdin.clear();
    }
}

fn names() -> Vec<(String, Vec<String>)> {
    display::commands()
        .as_array()
        .unwrap()
        .iter()
        .map(|group| {
            let names = group["commands"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|c| c["name"].as_str())
                .filter(|name| !LEFT_OUT.contains(name))
                .flat_map(|name| {
                    let mut all = vec![name.to_owned()];
                    if name == "release" {
                        all.splice(
                            0..0,
                            ["start", "pr", "tag"].map(|step| format!("release {step}")),
                        );
                    }
                    all
                })
                .collect();
            (group["group"].as_str().unwrap().to_owned(), names)
        })
        .collect()
}

fn find(path: &str) -> Option<clap::Command> {
    let mut command = Cli::command();
    for name in path.split_whitespace() {
        command = command.find_subcommand(name)?.clone();
    }
    Some(command)
}

fn arguments(command: &clap::Command) -> Vec<&Arg> {
    command
        .get_arguments()
        .filter(|a| {
            !matches!(
                a.get_id().as_str(),
                "help" | "version" | "json" | "interactive"
            )
        })
        .collect()
}
fn is_flag(arg: &Arg) -> bool {
    matches!(arg.get_action(), clap::ArgAction::SetTrue)
}
/// An option such as --worktree that also works without a value.
fn value_optional(arg: &Arg) -> bool {
    arg.get_num_args().is_some_and(|n| n.min_values() == 0) && !is_flag(arg)
}

/// Build the command line from form values, leaving out `skip`.
fn build(
    path: &str,
    command: &clap::Command,
    values: &BTreeMap<String, String>,
    skip: &[&str],
) -> Vec<String> {
    let mut args: Vec<_> = path.split_whitespace().map(String::from).collect();
    let value = |id: &str| values.get(&format!("{path}/{id}")).map(|s| s.trim());
    let mut options = vec![];
    for arg in arguments(command) {
        let id = arg.get_id().as_str();
        if skip.contains(&id) {
            continue;
        }
        let text = value(id).unwrap_or_default();
        if arg.is_positional() {
            if !text.is_empty() {
                args.push(text.into());
            }
            continue;
        }
        let long = arg.get_long().unwrap_or(id);
        if is_flag(arg) {
            if text == "on" {
                options.push(format!("--{long}"));
            }
        } else if !text.is_empty() {
            options.push(format!("--{long}={text}"));
        } else if value_optional(arg) && value(&format!("{id}?")) == Some("on") {
            options.push(format!("--{long}"));
        }
    }
    args.extend(options);
    args
}

fn request(
    path: &str,
    command: &clap::Command,
    values: &BTreeMap<String, String>,
    stdin: &str,
) -> Request {
    let full = build(path, command, values, &[]);
    let on = |id: &str| {
        values
            .get(&format!("{path}/{id}"))
            .is_some_and(|v| v == "on")
    };
    let stdin = stdin.to_owned();
    if ALWAYS_ACT.contains(&path) {
        return Request {
            apply: full,
            stdin,
            ..Default::default()
        };
    }
    if path == "commit" && !on("dry_run") {
        let mut preview = full.clone();
        preview.push("--dry-run".into());
        return Request {
            preview,
            apply: full,
            stdin,
        };
    }
    let acting: Vec<_> = ACTING.into_iter().filter(|id| on(id)).collect();
    if acting.is_empty() {
        return Request {
            preview: full,
            stdin,
            ..Default::default()
        };
    }
    let mut skip = acting.clone();
    for (flag, dependent) in DEPENDENT {
        if acting.contains(&flag) {
            skip.extend(dependent);
        }
    }
    // publish needs --head in its preview to check the reviewed commit.
    Request {
        preview: build(path, command, values, &skip),
        apply: full,
        stdin,
    }
}

/// Help text as a sentence for the list.
fn about(path: &str) -> String {
    if path == "release" {
        return "Create a local tag by hand. The guided steps are release start, pr and tag".into();
    }
    find(path)
        .and_then(|c| c.get_about().map(|a| a.to_string()))
        .unwrap_or_default()
}
fn shown(path: &str) -> &str {
    if path == "release" {
        "release --tag"
    } else {
        path
    }
}
/// Whether every word of the search is in the name or the description.
fn found(path: &str, about: &str, search: &str) -> bool {
    let text = format!("{} {about}", shown(path)).to_lowercase();
    search
        .to_lowercase()
        .split_whitespace()
        .all(|word| text.contains(word))
}

impl Editor {
    pub(super) fn all_commands(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let c = colors(ui);
        if self.commands.selected.is_empty() {
            self.commands.selected = "doctor".into();
        }
        let middle = rect.left() + (rect.width() * 0.52).round();
        let (left, right) = rect.split_left_right_at_x(middle);
        let margin = egui::Margin {
            left: 24,
            right: 12,
            top: 0,
            bottom: 0,
        };
        let inside = Frame::new().inner_margin(egui::Margin {
            left: 4,
            right: 16,
            top: 24,
            bottom: 24,
        });
        theme::region(ui, "command list", left, c.ground, margin, |ui| {
            ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| inside.show(ui, |ui| self.command_list(ui)));
        });
        theme::region(ui, "command form", right, c.surface, margin, |ui| {
            ScrollArea::vertical()
                .id_salt(&self.commands.selected)
                .auto_shrink(false)
                .show(ui, |ui| inside.show(ui, |ui| self.command_form(ui)));
        });
        let line = egui::Stroke::new(1., c.line);
        ui.painter().vline(middle, rect.y_range(), line);
        theme::focus_ring(ui, &[left, right]);
    }

    fn command_list(&mut self, ui: &mut Ui) {
        let c = colors(ui);
        let idle = !self.busy();
        ui.set_width(ui.available_width());
        theme::title(ui, "Commands");
        gap(ui);
        label(ui, "Find a command");
        ui.add(theme::edit(&mut self.commands.search).hint_text("tag, issue, check"))
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::SearchInput, true, "Find a command")
            });
        let mut any = false;
        for (group, names) in names() {
            let rows: Vec<_> = names
                .into_iter()
                .map(|name| (about(&name), name))
                .filter(|(about, name)| found(name, about, &self.commands.search))
                .collect();
            if rows.is_empty() {
                continue;
            }
            any = true;
            gap(ui);
            help(ui, &group);
            ui.spacing_mut().item_spacing.y = 0.;
            for (about, name) in rows {
                let here = self.commands.selected == name;
                let width = ui.available_width();
                let text =
                    ui.painter()
                        .layout(about.clone(), theme::regular(16.), c.muted, width - 190.);
                let size = egui::vec2(width, (text.size().y + 18.).max(44.));
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                response.widget_info(|| {
                    let text = format!("{}, {about}", shown(&name));
                    egui::WidgetInfo::selected(egui::Role::Button, idle, here, text)
                });
                if here || response.hovered() {
                    ui.painter().rect_filled(rect, 0, c.surface);
                }
                ui.painter().text(
                    egui::pos2(rect.left() + 12., rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    shown(&name),
                    theme::mono_semibold(14.),
                    c.ink,
                );
                let at = egui::pos2(rect.left() + 180., rect.center().y - text.size().y / 2.);
                ui.painter().galley(at, text, c.muted);
                let line = egui::Stroke::new(1., c.line);
                ui.painter().hline(rect.x_range(), rect.bottom(), line);
                if response.clicked() && idle && !here {
                    self.commands.open(&name);
                    self.runner.clear();
                }
            }
            ui.spacing_mut().item_spacing.y = 4.;
        }
        if !any {
            gap(ui);
            ui.label("No command matches. Try a shorter word.");
        }
    }

    fn command_form(&mut self, ui: &mut Ui) {
        let col = colors(ui);
        ui.set_width(ui.available_width());
        let idle = !self.unsaved && !self.busy();
        let c = &mut self.commands;
        let path = c.selected.clone();
        let Some(command) = find(&path) else { return };
        let name = shown(&path);
        ui.label(R::new(format!("versioner {name}")).font(theme::mono_semibold(20.)));
        ui.add_space(8.);
        let text = R::new(format!("{}.", about(&path))).color(col.muted);
        ui.add(egui::Label::new(text).wrap());
        gap(ui);
        ui.add_enabled_ui(!self.runner.busy(), |ui| options(ui, c, &path, &command));
        let request = request(&path, &command, &c.values, &c.stdin);
        ui.horizontal(|ui| {
            label(ui, "Same as running");
            if theme::link(ui, "Copy").clicked() {
                ui.ctx().copy_text(request.command(false));
            }
        });
        let text = R::new(request.command(false))
            .font(theme::mono(14.))
            .color(col.muted);
        ui.add(egui::Label::new(text).wrap());
        gap(ui);
        if self.unsaved {
            let text = "Save or discard your rule changes first.";
            let mut go = false;
            theme::notice(ui, col.release, "Not yet.", text, |ui| {
                go = ui.add(secondary("Go to Rules")).clicked();
            });
            if go {
                return self.go(Section::Rules);
            }
            gap(ui);
        }
        let place = format!("command {path}");
        self.runner.show(ui, &place, &request, &path, idle);
    }
}

/// One control for each option of a command.
fn options(ui: &mut Ui, c: &mut Commands, path: &str, command: &clap::Command) {
    let toggle = |ui: &mut Ui, values: &mut BTreeMap<String, String>, key: String, text: &str| {
        let mut on = values.get(&key).is_some_and(|v| v == "on");
        if theme::check(ui, &mut on, text).changed() {
            values.insert(key, if on { "on" } else { "" }.into());
        }
        on
    };
    for arg in arguments(command) {
        let id = arg.get_id().as_str();
        let key = format!("{path}/{id}");
        let about = arg.get_help().map(|h| h.to_string()).unwrap_or_default();
        let mut name = if id == "pr" {
            "PR".into()
        } else {
            id.replace('_', " ")
        };
        if let Some(first) = name.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        if arg.is_required_set() {
            name.push_str(" (required)");
        }
        if is_flag(arg) || value_optional(arg) {
            let key = if is_flag(arg) {
                key.clone()
            } else {
                format!("{key}?")
            };
            let on = toggle(ui, &mut c.values, key, &name);
            if !about.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(18.);
                    help(ui, &about);
                });
            }
            if is_flag(arg) {
                gap(ui);
                continue;
            }
            if !on {
                c.values.remove(&format!("{path}/{id}"));
                gap(ui);
                continue;
            }
        } else {
            label(ui, &name);
            if !about.is_empty() {
                help(ui, &about);
            }
        }
        let choices = arg.get_possible_values();
        let value = c.values.entry(key.clone()).or_default();
        if !choices.is_empty() {
            let mut all = vec![(String::new(), "Not set".to_owned(), true)];
            all.extend(choices.iter().map(|choice| {
                let name = choice.get_name().to_owned();
                (name.clone(), name, true)
            }));
            ui.push_id(&key, |ui| theme::choice(ui, "", 220., value, &all));
        } else {
            let editor = if id == "message" {
                egui::TextEdit::multiline(value)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .margin(12)
            } else {
                theme::edit(value)
            };
            ui.add(editor)
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &name));
        }
        gap(ui);
    }
    if matches!(path, "validate" | "plan") {
        label(
            ui,
            if path == "plan" {
                "JSON array of commit messages"
            } else {
                "Commit message, if no file is given"
            },
        );
        ui.add(
            egui::TextEdit::multiline(&mut c.stdin)
                .desired_rows(4)
                .desired_width(f32::INFINITY)
                .margin(12),
        );
        gap(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(path: &str, entries: &[(&str, &str)]) -> Request {
        let values = entries
            .iter()
            .map(|(id, v)| (format!("{path}/{id}"), v.to_string()))
            .collect();
        request(path, &find(path).unwrap(), &values, "")
    }
    fn parses(args: &[String]) {
        Cli::try_parse_from(std::iter::once("versioner".to_owned()).chain(args.iter().cloned()))
            .map(|_| ())
            .unwrap_or_else(|e| panic!("{args:?}: {e}"));
    }

    // A new command must be classified here before the window offers it, so one
    // that acts without an approval flag cannot run unreviewed.
    #[test]
    fn every_command_is_reviewed() {
        let offered: Vec<_> = names().into_iter().flat_map(|(_, n)| n).collect();
        let mut known = vec![
            "doctor",
            "policy",
            "start",
            "commit",
            "finish",
            "sync",
            "ticket",
            "branch",
            "route",
            "links",
            "sync-branches",
            "release start",
            "release pr",
            "release tag",
            "release",
            "readiness",
            "preview",
            "prepare",
            "candidate",
            "publish",
            "assets",
            "close-milestone",
            "validate",
            "plan",
            "hook",
        ];
        let mut sorted = offered.clone();
        sorted.sort();
        known.sort();
        assert_eq!(sorted, known);
        for name in offered {
            find(&name).unwrap();
        }
    }

    #[test]
    fn acting_commands_preview_first() {
        for (path, entries) in [
            ("release tag", &[("apply", "on"), ("allow_build", "on")][..]),
            ("finish", &[("apply", "on"), ("base", "main")]),
            ("finish", &[("create", "on"), ("all", "on")]),
            (
                "branch",
                &[("name", "feature/x"), ("create", "on"), ("remote", "on")],
            ),
            ("links", &[("issue", "4"), ("repair", "on")]),
            (
                "publish",
                &[("tag", "v1.0.0"), ("head", "abc"), ("apply", "on")],
            ),
            (
                "release",
                &[("tag", "v1.0.0"), ("head", "abc"), ("apply", "on")],
            ),
            ("commit", &[("message", "feat(core): x\n\nWhy")]),
            (
                "assets",
                &[
                    ("tag", "v1.0.0"),
                    ("build", "on"),
                    ("head", "abc"),
                    ("output", "out"),
                ],
            ),
            (
                "start",
                &[("title", "--x"), ("worktree?", "on"), ("apply", "on")],
            ),
        ] {
            let r = fill(path, entries);
            assert!(!r.preview.is_empty() && !r.apply.is_empty(), "{path}");
            assert_ne!(r.preview, r.apply);
            parses(&r.preview);
            parses(&r.apply);
            for flag in ["--apply", "--create", "--build", "--repair"] {
                assert!(!r.preview.iter().any(|a| a == flag), "{path}");
            }
        }
        let r = fill(
            "publish",
            &[("tag", "v1.0.0"), ("head", "abc"), ("apply", "on")],
        );
        assert!(r.preview.contains(&"--head=abc".to_owned()));
    }

    #[test]
    fn commands_without_a_preview_ask_first() {
        let r = fill("prepare", &[("tag", "v1.0.0"), ("head", "abc")]);
        assert!(r.preview.is_empty());
        parses(&r.apply);
        assert!(fill("doctor", &[]).apply.is_empty());
        assert!(fill("commit", &[("dry_run", "on")]).apply.is_empty());
    }

    #[test]
    fn search_matches_names_and_descriptions() {
        let hits = |search: &str| -> Vec<String> {
            names()
                .into_iter()
                .flat_map(|(_, names)| names)
                .filter(|name| found(name, &about(name), search))
                .collect()
        };
        assert_eq!(hits("").len(), 25);
        assert!(hits("DOCTOR").contains(&"doctor".to_owned()));
        assert!(hits("milestone").contains(&"close-milestone".to_owned()));
        assert!(hits("zzz").is_empty());
    }
}
