//! Forms for every CLI command, generated from the CLI definition itself.
use super::runner::{Request, quote};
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
    values: BTreeMap<String, String>,
    stdin: String,
}

impl Commands {
    pub fn open(&mut self, name: &str) {
        self.selected = name.into();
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

impl Editor {
    pub(super) fn all_commands(&mut self, ui: &mut Ui) {
        let enabled = self.ready(ui);
        ui.label("Every command, with the same options as the terminal. Commands that change something show a preview first.");
        let c = &mut self.commands;
        if c.selected.is_empty() {
            c.selected = "policy".into();
        }
        for (group, names) in names() {
            ui.small(group);
            ui.horizontal_wrapped(|ui| {
                for name in names {
                    let label = if name == "release" {
                        "release --tag"
                    } else {
                        &name
                    };
                    if ui.selectable_label(c.selected == name, label).clicked() {
                        c.selected = name.clone();
                        c.stdin.clear();
                    }
                }
            });
        }
        ui.separator();
        let path = c.selected.clone();
        let Some(command) = find(&path) else { return };
        ui.strong(format!("versioner {path}"));
        if path == "release" {
            ui.label("Preview a manual local tag. The guided steps are release start, pr and tag.");
        } else if let Some(about) = command.get_about() {
            ui.label(about.to_string());
        }
        for arg in arguments(&command) {
            let id = arg.get_id().as_str();
            let key = format!("{path}/{id}");
            let help = arg.get_help().map(|h| h.to_string()).unwrap_or_default();
            let name = match arg.get_long() {
                Some(long) => format!("--{long}"),
                None => id.to_uppercase(),
            };
            let label = format!(
                "{name}{}{}",
                if arg.is_required_set() {
                    " (required)"
                } else {
                    ""
                },
                if help.is_empty() {
                    String::new()
                } else {
                    format!("   {help}")
                }
            );
            let toggle =
                |ui: &mut Ui, values: &mut BTreeMap<String, String>, key: String, label: &str| {
                    let mut on = values.get(&key).is_some_and(|v| v == "on");
                    if ui.checkbox(&mut on, label).changed() {
                        values.insert(key, if on { "on" } else { "" }.into());
                    }
                    on
                };
            if is_flag(arg) {
                toggle(ui, &mut c.values, key, &label);
                continue;
            }
            if value_optional(arg) {
                if !toggle(ui, &mut c.values, format!("{key}?"), &label) {
                    c.values.remove(&key);
                    continue;
                }
            } else {
                ui.label(label);
            }
            let choices = arg.get_possible_values();
            let value = c.values.entry(key.clone()).or_default();
            if !choices.is_empty() {
                egui::ComboBox::from_id_salt(&key)
                    .selected_text(if value.is_empty() {
                        "Not set".to_owned()
                    } else {
                        value.clone()
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(value, String::new(), "Not set");
                        for choice in choices {
                            let name = choice.get_name().to_owned();
                            ui.selectable_value(value, name.clone(), name);
                        }
                    });
            } else if id == "message" {
                ui.add(
                    egui::TextEdit::multiline(value)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );
            } else {
                ui.add(
                    egui::TextEdit::singleline(value)
                        .desired_width(f32::INFINITY)
                        .margin(8),
                );
            }
        }
        if matches!(path.as_str(), "validate" | "plan") {
            ui.label(if path == "plan" {
                "JSON array of commit messages"
            } else {
                "Commit message, if no file is given"
            });
            ui.add(
                egui::TextEdit::multiline(&mut c.stdin)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
        }
        let request = request(&path, &command, &c.values, &c.stdin);
        let shown = if request.apply.is_empty() {
            &request.preview
        } else {
            &request.apply
        };
        let line = shown.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ");
        ui.horizontal_wrapped(|ui| {
            ui.label(R::new(format!("versioner {line}")).monospace());
            if ui.small_button("Copy").clicked() {
                ui.ctx().copy_text(format!("versioner {line}"));
            }
        });
        self.runner.show(
            ui,
            &format!("command {path}"),
            Some(request),
            "Run",
            enabled,
        );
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
}
