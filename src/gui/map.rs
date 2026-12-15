//! The branch map: where the repository is, drawn from local Git data only.
use super::runner;
use super::*;
use policy::Bump;
use theme::Palette;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Stop {
    #[default]
    Start,
    Commit,
    Pull,
    Sync,
    Release,
    ReleasePrs,
    Tag,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum At {
    /// A feature or hotfix branch, or any work branch without Gitflow.
    Work,
    /// A Gitflow release branch.
    Release,
    /// The release or integration branch.
    Base,
    /// No branch, or one the policy does not know.
    #[default]
    Elsewhere,
}

/// What the repository looks like, without saying how it was found out.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Facts {
    pub gitflow: bool,
    pub at: At,
    pub hotfix: bool,
    /// A release or hotfix is merged into the release branch without a tag.
    pub pending: bool,
    /// The release branch's version already has its tag.
    pub shipped: bool,
    /// Files differ from the last commit.
    pub changed: bool,
    /// The tip is on its base's first-parent history: nothing committed yet.
    pub unstarted: bool,
    /// Every branch that needs the work contains it.
    pub merged: bool,
    /// A local base is behind its origin copy.
    pub behind: bool,
    /// origin has the branch at the same commit.
    pub pushed: bool,
    /// Unreleased commits raise the version.
    pub moves: bool,
}

/// The stop for these facts, and whether it waits for a merge on GitHub.
pub(super) fn here(f: &Facts) -> (Stop, bool) {
    let stop = match f.at {
        _ if f.pending => Stop::Tag,
        At::Release if f.shipped => Stop::Start,
        At::Release => Stop::ReleasePrs,
        At::Work if f.changed || f.unstarted => Stop::Commit,
        At::Work if f.merged && f.behind => Stop::Sync,
        At::Work if f.merged && f.gitflow && !f.hotfix => Stop::Release,
        At::Work if f.merged => Stop::Tag,
        At::Work if f.pushed => return (Stop::Sync, true),
        At::Work => Stop::Pull,
        At::Base if f.moves && f.gitflow => Stop::Release,
        At::Base if f.moves => Stop::Tag,
        _ => Stop::Start,
    };
    (stop, false)
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Change {
    pub staged: char,
    pub unstaged: char,
    pub path: String,
}
impl Change {
    pub fn included(&self) -> bool {
        !matches!(self.staged, ' ' | '?')
    }
    pub fn conflict(&self) -> bool {
        self.staged == 'U'
            || self.unstaged == 'U'
            || matches!((self.staged, self.unstaged), ('A', 'A') | ('D', 'D'))
    }
}
pub(super) fn parse_changes(status: &str) -> Vec<Change> {
    status
        .split('\0')
        .filter_map(|entry| {
            let mut chars = entry.chars();
            let (staged, unstaged) = (chars.next()?, chars.next()?);
            Some(Change {
                staged,
                unstaged,
                path: entry.get(3..)?.to_owned(),
            })
        })
        .collect()
}

/// A local base branch compared with the last known origin copy.
#[derive(Clone, Debug)]
pub(super) struct Base {
    pub name: String,
    pub ahead: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Snapshot {
    pub facts: Facts,
    pub here: Stop,
    /// Waiting for a merge on GitHub.
    pub waiting: bool,
    /// The checked-out branch, or empty.
    pub branch: String,
    pub main: String,
    /// Where work merges first: develop, the integration branch or main.
    pub target: String,
    /// The commit, branch and staged content, to notice outside changes.
    pub state: String,
    pub changes: Vec<Change>,
    pub bases: Vec<Base>,
    pub last_tag: Option<String>,
    /// The last released version, or the initial one.
    pub current: Option<semver::Version>,
    /// The tag that is being worked towards.
    pub tag: Option<String>,
    pub release_branch: Option<String>,
    /// The bump already pending for the next release of this work.
    pub bump: Option<Bump>,
    /// Unreleased commits on the integration branch, oldest first.
    pub commits: Vec<Value>,
    pub cargo: bool,
    pub problem: String,
}

fn bump_of(report: &Value) -> Option<Bump> {
    serde_json::from_value(report["bump"].clone()).ok()
}

/// Read the repository. This never contacts a remote.
fn load(yaml: &str) -> Result<Snapshot> {
    let mut r = Rules::parse(yaml)?;
    // The map needs versions, not rendered notes.
    r.policy.release.changelog = false;
    let gitflow = r.gitflow();
    let main = r.policy.branch.main.clone();
    let target = workflow::target(&r).to_owned();
    let root = git(&["rev-parse", "--show-toplevel"])?;
    let status = [
        "-C",
        &root,
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
    ];
    let mut s = Snapshot {
        branch: current().unwrap_or_default(),
        state: runner::state(),
        changes: parse_changes(&git(&status)?),
        cargo: PathBuf::from(&root).join("Cargo.toml").is_file(),
        main: main.clone(),
        target: target.clone(),
        ..Default::default()
    };
    let sha = |name: &str| git(&["rev-parse", "--verify", "--quiet", name]).ok();
    let copies = |base: &str| {
        [
            format!("refs/heads/{base}"),
            format!("refs/remotes/origin/{base}"),
        ]
        .map(|name| sha(&name))
    };
    let inside =
        |commit: &str, tip: &str| git(&["merge-base", "--is-ancestor", commit, tip]).is_ok();
    let f = &mut s.facts;
    f.gitflow = gitflow;
    f.changed = !s.changes.is_empty();
    for name in std::collections::BTreeSet::from([&main, &target]) {
        if let [Some(local), Some(remote)] = copies(name) {
            f.behind |= local != remote && inside(&local, &remote);
            s.bases.push(Base {
                name: name.clone(),
                ahead: local != remote && !inside(&local, &remote),
            });
        }
    }
    f.at = if s.branch == main || s.branch == target {
        At::Base
    } else if s.branch.is_empty() || r.check_branch(&s.branch).is_err() {
        At::Elsewhere
    } else if gitflow && s.branch.starts_with("release/") {
        At::Release
    } else {
        At::Work
    };
    f.hotfix = gitflow && s.branch.starts_with("hotfix/");
    let head = sha("HEAD");
    if let (At::Work, Some(head)) = (f.at, &head) {
        let (origin, needed) = if gitflow {
            let path = gitflow::path(&main, &s.branch)?;
            (path.origin, path.destinations)
        } else {
            (target.as_str(), vec![target.as_str()])
        };
        f.unstarted = copies(origin).iter().flatten().any(|tip| {
            git(&["rev-list", "--first-parent", tip])
                .is_ok_and(|list| list.lines().any(|id| id == head))
        });
        f.merged = needed
            .iter()
            .all(|base| copies(base).iter().flatten().any(|tip| inside(head, tip)));
        f.pushed = sha(&format!("refs/remotes/origin/{}", s.branch)).as_ref() == Some(head);
    }

    let tag_name = |version: &str| r.policy.release.tag_format.replace("{version}", version);
    let production = production_ref(&r);
    if gitflow
        && let Ok(tip) = &production
        && sha(tip).is_some()
    {
        match release::pending_merge(&r, tip) {
            Ok((Some(pending), _)) => {
                f.pending = true;
                // Only a hotfix waits without a name for its tag.
                f.hotfix = pending["tag"].is_null();
                s.tag = pending["tag"].as_str().map(String::from);
                if s.tag.is_none()
                    && let Some(id) = pending["head"].as_str()
                    && let Ok(p) = preview_with_main(&r, None, id.into(), id)
                {
                    s.tag = p["tag"].as_str().map(String::from);
                }
            }
            Ok(_) => {}
            Err(e) => s.problem = format!("{e:#}"),
        }
    }
    let preview = |head: &str| -> Result<Value> {
        let main = production.as_ref().map_err(|e| anyhow::anyhow!("{e:#}"))?;
        preview_with_main(&r, None, head.into(), main)
    };
    let mut known = |report: &Value| {
        s.last_tag = report["base"]
            .as_str()
            .and_then(|t| t.strip_prefix("refs/tags/"))
            .map(String::from);
        s.current = report["current"].as_str().and_then(|v| stable(v).ok());
    };
    let mut next = None;
    if let Some(tip) = github::target_tip(&target) {
        match preview(&tip) {
            Ok(report) => {
                known(&report);
                s.bump = bump_of(&report);
                f.moves = s.bump.is_some_and(|b| b > Bump::None);
                next = report["next"].as_str().map(String::from);
                s.commits = report["commits"].as_array().cloned().unwrap_or_default();
            }
            Err(e) if s.problem.is_empty() => s.problem = format!("{e:#}"),
            Err(_) => {}
        }
    }
    if matches!(f.at, At::Work | At::Release)
        && let Some(head) = &head
        && let Ok(report) = preview(head)
    {
        known(&report);
        let own = bump_of(&report);
        // A hotfix ships without the changes that wait on develop.
        s.bump = if f.hotfix || f.at == At::Release {
            own
        } else {
            own.max(s.bump)
        };
        if f.hotfix && !f.pending {
            s.tag = report["tag"].as_str().map(String::from);
        }
    }
    if f.at == At::Release {
        let version = s.branch.trim_start_matches("release/").to_owned();
        let version = r
            .branch
            .captures(&s.branch)
            .map_or(version, |c| c["description"].to_owned());
        let tag = tag_name(&version);
        f.shipped = sha(&format!("refs/tags/{tag}")).is_some();
        if !f.pending && !f.shipped {
            s.release_branch = Some(s.branch.clone());
            s.tag = Some(tag);
        }
    }
    if s.release_branch.is_none() && gitflow && !f.hotfix {
        let version = match (&s.tag, f.pending) {
            (Some(tag), true) => r.tag.captures(tag).map(|c| c["version"].to_owned()),
            _ if f.moves || s.bump.is_some_and(|b| b > Bump::None) => match (&s.current, s.bump) {
                (Some(current), Some(bump)) => {
                    next_version(current, bump).ok().map(|v| v.to_string())
                }
                _ => next.clone(),
            },
            _ => None,
        };
        s.release_branch = version.as_ref().map(|v| format!("release/{v}"));
        s.tag = s.tag.take().or(version.map(|v| tag_name(&v)));
    } else if !gitflow && s.tag.is_none() && f.moves {
        s.tag = next.map(|v| tag_name(&v));
    }
    (s.here, s.waiting) = here(f);
    Ok(s)
}

/// Reads the repository in the background and keeps the last result on screen.
#[derive(Default)]
pub(super) struct Loader {
    pending: Option<Receiver<Snapshot>>,
    wanted: bool,
    /// Paths to include in the next commit, or to leave out of it.
    jobs: Vec<(bool, String)>,
    staging: bool,
    pub shown: Snapshot,
    pub loaded: bool,
}
impl Loader {
    pub fn refresh(&mut self) {
        self.wanted = true;
    }
    pub fn stage(&mut self, include: bool, path: &str) {
        self.jobs.push((include, path.to_owned()));
        self.wanted = true;
    }
    /// Whether staged files are about to change.
    pub fn staging(&self) -> bool {
        self.staging || !self.jobs.is_empty()
    }
    pub fn busy(&self) -> bool {
        self.wanted || self.pending.is_some()
    }
    /// Whether a new snapshot arrived.
    pub fn poll(&mut self, ctx: &egui::Context, yaml: &str) -> bool {
        let arrived = match self.pending.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(snapshot)) => {
                self.shown = snapshot;
                self.loaded = true;
                self.pending = None;
                self.staging = false;
                true
            }
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                self.pending = None;
                self.staging = false;
                false
            }
            _ => false,
        };
        if self.wanted && self.pending.is_none() {
            self.wanted = false;
            let jobs = std::mem::take(&mut self.jobs);
            self.staging = !jobs.is_empty();
            let (tx, rx) = channel();
            self.pending = Some(rx);
            let (ctx, yaml) = (ctx.clone(), yaml.to_owned());
            std::thread::spawn(move || {
                let staged = jobs.iter().try_for_each(|(on, path)| stage(*on, path));
                let mut snapshot = load(&yaml).unwrap_or_else(|e| Snapshot {
                    problem: format!("{e:#}"),
                    ..Default::default()
                });
                if let Err(e) = staged {
                    snapshot.problem = format!("{e:#}");
                }
                let _ = tx.send(snapshot);
                ctx.request_repaint();
            });
        }
        arrived
    }
}

fn stage(include: bool, path: &str) -> Result<()> {
    let root = git(&["rev-parse", "--show-toplevel"])?;
    let mut args = vec!["-C", &root, "--literal-pathspecs"];
    if include {
        args.extend(["add", "-A"]);
    } else if git(&["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok() {
        args.extend(["reset", "-q"]);
    } else {
        // There is no commit to reset to yet.
        args.extend(["rm", "-r", "-q", "--cached"]);
    }
    args.extend(["--", path]);
    git(&args).map(|_| ())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Click {
    Stop(Stop),
    Breaking,
}

pub(super) struct View<'a> {
    pub snapshot: &'a Snapshot,
    /// The stop on screen, unless another view covers it.
    pub viewed: Option<Stop>,
    /// Draw the hotfix route.
    pub hotfix: bool,
    pub enabled: bool,
}

const LANES: f32 = 200.;

fn truncated(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

pub(super) fn show(ui: &mut Ui, rect: egui::Rect, v: &View) -> Option<Click> {
    let c: &Palette = colors(ui);
    let s = v.snapshot;
    let f = &s.facts;
    ui.painter().rect_filled(rect, 0, c.surface);
    let line = egui::Stroke::new(1., c.line);
    ui.painter().hline(rect.x_range(), rect.bottom(), line);
    if s.main.is_empty() {
        return None;
    }
    let left = rect.left() + 28. + LANES;
    let width = rect.right() - 28. - left;
    let at = |x: f32, y: f32| egui::pos2(left + width * x / 100., rect.top() + y);
    const MAIN: f32 = 48.;
    const RELEASE: f32 = 92.;
    const DEVELOP: f32 = 134.;
    const WORK: f32 = 176.;
    let integrated = s.target != s.main;
    let work_color = if v.hotfix { c.hotfix } else { c.feature };
    let (base_y, base_color) = if integrated {
        (DEVELOP, c.develop)
    } else {
        (MAIN, c.main)
    };
    let releases = f.gitflow && !v.hotfix;
    let x = |stop: Stop| match stop {
        Stop::Start => 25.,
        Stop::Commit => 35.,
        Stop::Pull => 45.,
        Stop::Sync => 56.,
        Stop::Release => 67.5,
        Stop::ReleasePrs => 78.5,
        Stop::Tag if releases => 91.5,
        Stop::Tag => 70.,
    };
    let here = s.here;
    let now = x(here);

    let painter = ui.painter().with_clip_rect(rect);
    let solid = |points: Vec<egui::Pos2>, color| {
        painter.line(points, egui::Stroke::new(4., color));
    };
    let path = |points: Vec<egui::Pos2>, color, travelled: bool| {
        if travelled {
            solid(points, color);
        } else {
            let stroke = egui::Stroke::new(4., color);
            painter.extend(egui::Shape::dashed_line(&points, stroke, 2., 7.));
        }
    };
    // Each transition leaves its lane horizontally and joins the next one level.
    let curve = |a: egui::Pos2, b: egui::Pos2| {
        let mid = (a.x + b.x) / 2.;
        let points = [a, egui::pos2(mid, a.y), egui::pos2(mid, b.y), b];
        egui::epaint::CubicBezierShape::from_points_stroke(
            points,
            false,
            egui::Color32::TRANSPARENT,
            egui::Stroke::NONE,
        )
        .flatten(Some(0.1))
    };

    // Long-lived lanes.
    let mut lanes = vec![(MAIN, s.main.as_str(), c.main)];
    if integrated {
        lanes.push((DEVELOP, s.target.as_str(), c.develop));
    }
    for (y, _, color) in &lanes {
        solid(vec![at(now, *y), at(100., *y)], color.gamma_multiply(0.3));
        solid(vec![at(0., *y), at(now, *y)], *color);
    }

    // The release branch.
    if releases {
        let begun = here >= Stop::ReleasePrs;
        let tagged = here == Stop::Tag;
        path(
            curve(at(59.5, DEVELOP), at(65.5, RELEASE)),
            c.release,
            begun,
        );
        let end = if tagged {
            84.
        } else if begun {
            now
        } else {
            65.5
        };
        path(vec![at(65.5, RELEASE), at(end, RELEASE)], c.release, true);
        path(vec![at(end, RELEASE), at(84., RELEASE)], c.release, false);
        for lane in [MAIN, DEVELOP] {
            path(curve(at(84., RELEASE), at(91.5, lane)), c.release, tagged);
        }
        if let Some(name) = &s.release_branch {
            lanes.push((RELEASE, name, c.release));
        }
    } else if integrated && !f.gitflow {
        let merged = here == Stop::Tag;
        path(curve(at(59., DEVELOP), at(68., MAIN)), c.develop, merged);
    }

    // The work branch.
    let start_y = if v.hotfix { MAIN } else { base_y };
    let begun = here > Stop::Start;
    let merged = here > Stop::Sync || (here == Stop::Sync && !s.waiting);
    path(curve(at(16., start_y), at(23.5, WORK)), work_color, begun);
    let end = if here >= Stop::Sync {
        48.
    } else if begun {
        now
    } else {
        23.5
    };
    path(vec![at(23.5, WORK), at(end, WORK)], work_color, true);
    path(vec![at(end, WORK), at(48., WORK)], work_color, false);
    path(curve(at(48., WORK), at(56., base_y)), work_color, merged);
    if v.hotfix {
        path(curve(at(48., WORK), at(56., MAIN)), work_color, merged);
    }
    let generic = if v.hotfix { "hotfix" } else { "feature" };
    let on_work = f.at == At::Work && (f.gitflow || !v.hotfix);
    let name = if on_work {
        s.branch.as_str()
    } else if f.gitflow {
        generic
    } else {
        "work branch"
    };
    lanes.push((WORK, name, work_color));

    // Lane names.
    for (y, name, color) in &lanes {
        let text = truncated(ui, name, theme::mono(14.), *color, LANES - 6.);
        let place = egui::pos2(rect.left() + 28., rect.top() + y - text.size().y / 2.);
        let area = egui::Rect::from_min_size(place, text.size());
        ui.painter().galley(place, text, *color);
        ui.interact(
            area,
            ui.scope_id().with(("lane", *y as i32)),
            egui::Sense::hover(),
        )
        .on_hover_text(*name);
    }

    // The last release and what came after it.
    if let Some(tag) = &s.last_tag {
        let center = at(2.8, MAIN);
        painter.circle_filled(center, 6., c.main);
        painter.text(
            center - egui::vec2(6., 20.),
            egui::Align2::LEFT_CENTER,
            tag,
            theme::mono(14.),
            c.main,
        );
    }
    let mut click = None;
    let newest = &s.commits[s.commits.len().saturating_sub(5)..];
    let step = if newest.len() == 5 { 2.8 } else { 3.6 };
    let first = if integrated { 4. } else { 6. };
    for (i, commit) in newest.iter().enumerate() {
        let center = at(first + step * i as f32, base_y);
        let title = commit["title"].as_str().unwrap_or_default();
        let breaks = commit["bump"] == "major";
        let noted = commit["breaking"].as_array().is_some_and(|b| !b.is_empty());
        let size = egui::Vec2::splat(if breaks { 24. } else { 14. });
        let area = egui::Rect::from_center_size(center, size);
        let sense = if breaks && v.enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let id = ui.scope_id().with(("commit", i));
        let response = ui.interact(area, id, sense);
        if breaks {
            let r = 11.;
            let points = vec![
                center - egui::vec2(0., r),
                center + egui::vec2(r, 0.),
                center + egui::vec2(0., r),
                center - egui::vec2(r, 0.),
            ];
            let state = if noted {
                "with an upgrade note"
            } else {
                "without an upgrade note"
            };
            response.widget_info(|| {
                let name = format!("Breaking change {state}: {title}");
                egui::WidgetInfo::labeled(egui::Role::Button, v.enabled, name)
            });
            let fill = if noted { base_color } else { c.surface };
            painter.add(egui::Shape::convex_polygon(
                points,
                fill,
                egui::Stroke::new(3., base_color),
            ));
            if response.clicked() {
                click = Some(Click::Breaking);
            }
            response.on_hover_text(format!("{title}\nBreaks something, {state}"));
        } else {
            painter.circle_filled(center, 6., base_color);
            response.on_hover_text(title);
        }
    }

    // Stops, from left to right.
    let tag = s
        .tag
        .as_ref()
        .map_or("Tag".to_owned(), |tag| format!("Tag {tag}"));
    let pull = if v.hotfix {
        "Pull requests"
    } else {
        "Pull request"
    };
    let nudge = if width < 800. { 6. } else { 0. };
    for (stop, name, y, color, above) in [
        (Stop::Start, "Start", WORK, work_color, false),
        (Stop::Commit, "Commit", WORK, work_color, false),
        (Stop::Pull, pull, WORK, work_color, false),
        (Stop::Sync, "Sync", base_y, base_color, false),
        (Stop::Release, "Start release", RELEASE, c.release, true),
        (Stop::ReleasePrs, "Release PRs", RELEASE, c.release, true),
        (Stop::Tag, tag.as_str(), MAIN, c.main, true),
    ] {
        if matches!(stop, Stop::Release | Stop::ReleasePrs) && !releases {
            continue;
        }
        let center = at(x(stop), y);
        let (current, viewed) = (stop == here, v.viewed == Some(stop));
        let state = if current {
            "you are here"
        } else if stop < here {
            "done"
        } else {
            "later"
        };
        let font = if current || viewed {
            theme::extrabold(15.)
        } else {
            theme::regular(15.)
        };
        let text_color = if viewed { c.on } else { c.ink };
        let text = truncated(ui, name, font, text_color, 150.);
        let offset = if above { -38. } else { 17. };
        let shift = match stop {
            Stop::Release | Stop::Commit => -nudge,
            Stop::ReleasePrs | Stop::Pull => nudge,
            _ => 0.,
        };
        let half = text.size().x / 2. + 8.;
        let middle = (center.x + shift).min(rect.right() - 12. - half);
        let label = egui::Rect::from_min_size(
            egui::pos2(middle - half, center.y + offset - 1.),
            egui::vec2(half * 2., 22.),
        );
        let target = egui::Rect::from_center_size(center, egui::vec2(44., 24.))
            .union(label)
            .intersect(egui::Rect::from_x_y_ranges(
                center.x - half.max(22.)..=center.x + half.max(22.),
                rect.y_range(),
            ));
        let sense = if v.enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let response = ui.interact(target, ui.scope_id().with(("stop", stop as u8)), sense);
        response.widget_info(|| {
            let name = format!("{name}, {state}");
            egui::WidgetInfo::selected(egui::Role::Tab, v.enabled, viewed, name)
        });
        if current {
            painter.circle_filled(center, 12., color);
            painter.circle_filled(center, 5., c.surface);
        } else if stop < here {
            painter.circle_filled(center, 8., color);
        } else {
            painter.circle_filled(center, 8., color);
            painter.circle_filled(center, 4., c.surface);
        }
        if viewed {
            painter.rect_filled(label, 3, color);
        } else if response.hovered() && v.enabled {
            painter.rect_filled(label, 3, c.ground);
        }
        let place = label.center() - text.size() / 2.;
        painter.galley(place, text, text_color);
        if response.clicked() {
            click = Some(Click::Stop(stop));
        }
        if v.enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    }
    click
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn here_follows_the_repository() {
        let flow = Facts {
            gitflow: true,
            ..Default::default()
        };
        let work = Facts {
            at: At::Work,
            ..flow.clone()
        };
        let merged = Facts {
            merged: true,
            pushed: true,
            moves: true,
            ..work.clone()
        };
        let release = Facts {
            at: At::Release,
            changed: true,
            moves: true,
            ..flow.clone()
        };
        let base = Facts {
            at: At::Base,
            ..flow.clone()
        };
        for (facts, stop, waiting) in [
            // A merged release waits for its tag, whatever is checked out.
            (
                Facts {
                    pending: true,
                    ..release.clone()
                },
                Stop::Tag,
                false,
            ),
            (
                Facts {
                    pending: true,
                    ..flow.clone()
                },
                Stop::Tag,
                false,
            ),
            (release.clone(), Stop::ReleasePrs, false),
            (
                Facts {
                    shipped: true,
                    ..release
                },
                Stop::Start,
                false,
            ),
            (
                Facts {
                    changed: true,
                    ..merged.clone()
                },
                Stop::Commit,
                false,
            ),
            // A new branch is contained in its base like a merged one.
            (
                Facts {
                    unstarted: true,
                    ..merged.clone()
                },
                Stop::Commit,
                false,
            ),
            (
                Facts {
                    behind: true,
                    ..merged.clone()
                },
                Stop::Sync,
                false,
            ),
            (merged.clone(), Stop::Release, false),
            (
                Facts {
                    hotfix: true,
                    ..merged.clone()
                },
                Stop::Tag,
                false,
            ),
            (
                Facts {
                    gitflow: false,
                    ..merged
                },
                Stop::Tag,
                false,
            ),
            (
                Facts {
                    pushed: true,
                    ..work.clone()
                },
                Stop::Sync,
                true,
            ),
            (work, Stop::Pull, false),
            (
                Facts {
                    moves: true,
                    ..base.clone()
                },
                Stop::Release,
                false,
            ),
            (
                Facts {
                    moves: true,
                    gitflow: false,
                    ..base.clone()
                },
                Stop::Tag,
                false,
            ),
            (base, Stop::Start, false),
            (
                Facts {
                    moves: true,
                    changed: true,
                    ..flow
                },
                Stop::Start,
                false,
            ),
        ] {
            assert_eq!(here(&facts), (stop, waiting), "{facts:?}");
        }
    }

    #[test]
    fn status_entries_keep_their_paths() {
        let changes = parse_changes(" M a b.txt\0MM src/é.rs\0?? new\0");
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].path, "a b.txt");
        assert_eq!((changes[1].staged, changes[1].unstaged), ('M', 'M'));
        assert_eq!(changes[1].path, "src/é.rs");
        assert!(parse_changes("").is_empty());
    }
}
