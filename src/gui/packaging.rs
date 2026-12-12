use super::*;
use package::{Package, Plan};

pub(super) struct Settings {
    destination: String,
    preview: Option<Plan>,
    snapshot: String,
    status: String,
    pending: Option<Receiver<Result<Option<Plan>>>>,
}

impl Default for Settings {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let downloads = home.join("Downloads");
        let folder = if downloads.is_dir() { downloads } else { home };
        Self {
            destination: folder.display().to_string(),
            preview: None,
            snapshot: String::new(),
            status: String::new(),
            pending: None,
        }
    }
}
impl Settings {
    pub(super) fn show(&mut self, ui: &mut Ui, p: &mut Policy) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(Some(plan))) => self.preview = Some(plan),
                Ok(Ok(None)) => self.status = "ZIP created.".into(),
                Ok(Err(err)) => self.status = format!("{err:#}"),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    ui.label("Reading package files…");
                    return;
                }
                Err(_) => self.status = "Package operation interrupted".into(),
            }
            self.pending = None;
        }
        standalone(ui, &mut p.release.assets);
        ui.add_space(6.);
        ui.separator();
        ui.colored_label(MINT, "ZIP archive");
        let mut enabled = p.release.package.is_some();
        if ui
            .checkbox(&mut enabled, "Create a ZIP for releases")
            .changed()
        {
            p.release.package = enabled.then(|| Package {
                name: "release-{version}".into(),
                paths: vec!["README.md".into()],
            });
            self.preview = None;
            self.status.clear();
        }
        ui.label("Bundle existing files after tagging. Nothing is uploaded or installed.");
        let Some(pkg) = &mut p.release.package else {
            return;
        };
        ui.spacing_mut().item_spacing.y = 6.;
        ui.separator();
        ui.colored_label(MINT, "Archive name");
        ui.horizontal_wrapped(|ui| {
            ui.text_edit_singleline(&mut pkg.name);
            ui.label(".zip");
        });
        ui.label("Use {version} for the release number, for example app-1.2.0.zip.");
        ui.add_space(6.);
        ui.separator();
        ui.colored_label(MINT, "Contents");
        ui.label("Use paths from the repository root. Folders include hidden and ignored files.");
        ui.horizontal_wrapped(|ui| {
            for (label, path) in [
                ("+ Documentation", "docs"),
                ("+ Installer", "dist/setup.exe"),
                ("+ ZIP", "dist/assets.zip"),
                ("+ File or folder", ""),
            ] {
                if ui.button(label).clicked() {
                    pkg.paths.push(path.into());
                }
            }
        });
        let mut remove = None;
        for (i, path) in pkg.paths.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(path)
                        .desired_width((ui.available_width() - 90.).max(100.))
                        .hint_text("README.md"),
                );
                if ui.button("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            pkg.paths.remove(i);
        }
        ui.add_space(6.);
        ui.separator();
        ui.colored_label(MINT, "Local output");
        field(
            ui,
            "Destination folder (this session only)",
            &mut self.destination,
        );
        let yaml = serde_yaml::to_string(p).unwrap();
        let snapshot = format!("{yaml}\n{}", self.destination);
        if snapshot != self.snapshot {
            self.preview = None;
            self.status.clear();
            self.snapshot = snapshot;
        }
        let preview_clicked = ui.add(primary("Preview contents")).clicked();
        let mut build = false;
        if !self.status.is_empty() {
            ui.label(&self.status);
        }
        if let Some(plan) = &self.preview {
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong(format!(
                    "{} files · {} bytes",
                    plan.files.len(),
                    plan.files.values().sum::<u64>()
                ));
                ui.monospace(plan.output.display().to_string());
                if let Some(tag) = &plan.tag {
                    ui.label(format!("{tag} · {}", &plan.head[..8]));
                    build = ui.button("Build ZIP").clicked();
                } else {
                    ui.label(
                        "Build ZIP becomes available when the current commit has a release tag.",
                    );
                }
                egui::ScrollArea::vertical()
                    .max_height(160.)
                    .show(ui, |ui| {
                        for file in plan.files.keys() {
                            ui.monospace(file);
                        }
                    });
            });
        }

        if preview_clicked || build {
            let plan = self.preview.take();
            let dir = PathBuf::from(&self.destination);
            let ctx = ui.ctx().clone();
            let (tx, rx) = channel();
            self.pending = Some(rx);
            self.status.clear();
            std::thread::spawn(move || {
                let result = if build {
                    package::build(&yaml, &plan.unwrap()).map(|_| None)
                } else {
                    package::inspect(&yaml, &dir).map(Some)
                };
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        }
    }
}

fn standalone(ui: &mut Ui, assets: &mut Option<assets::Recipe>) {
    ui.colored_label(MINT, "Standalone files");
    ui.label("Release individual files, such as a header or PDF. An agent can build and check them at the tag.");
    if assets.is_none() {
        ui.horizontal_wrapped(|ui|{
            if ui.button("+ Existing file").clicked(){
                *assets=Some(assets::Recipe{files:vec![String::new()],..Default::default()});
            }
            if ui.button("+ Generated header example").clicked(){
                *assets=Some(assets::Recipe{
                    files:vec!["dist/libobd2.h".into()],
                    build:vec!["python3 scripts/amalgamate.py -o dist/libobd2.h --version {version}".into()],
                    check:vec!["gcc -std=c99 -Wall -Wextra -Werror -x c -fsyntax-only dist/libobd2.h".into(),
                    "gcc -std=c99 -Wall -Wextra -Werror -DLIBOBD2_IMPLEMENTATION -x c -fsyntax-only dist/libobd2.h".into()],
                });
            }
        });
        return;
    }
    ui.scope(|ui|{
        let recipe = assets.as_mut().unwrap();
        ui.spacing_mut().item_spacing.y=6.;
        rows(ui,"Files",&mut recipe.files,"docs/manual.pdf");
        rows(ui,"Build commands",&mut recipe.build,"python3 scripts/build.py --version {version}");
        rows(ui,"Checks",&mut recipe.check,"make check");
        ui.label("Commands run in order with your permissions. Leave both lists empty for existing files.");
        ui.collapsing("Agent instructions",|ui|{
            ui.label("Save and commit the recipe before tagging. Review the tagged commands first.");
            ui.monospace("versioner assets --tag TAG --json");
            ui.label("After approval, add these options to build in a temporary checkout.");
            ui.monospace("--build --head SHA --output NEW_DIRECTORY");
        });
        if ui.small_button("Remove standalone recipe").clicked(){*assets=None;}
    });
}

fn rows(ui: &mut Ui, label: &str, values: &mut Vec<String>, hint: &str) {
    ui.horizontal(|ui| {
        ui.strong(label);
        if ui.small_button("+ Add").clicked() {
            values.push(String::new());
        }
    });
    let mut remove = None;
    for (index, value) in values.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(value)
                    .hint_text(hint)
                    .desired_width((ui.available_width() - 90.).max(100.)),
            );
            if ui.button("Remove").clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        values.remove(index);
    }
}
