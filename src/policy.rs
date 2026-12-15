use anyhow::{Context, Result, ensure};
use regex::Regex;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! policy_struct {
 ($name:ident {$($field:ident:$ty:ty),*})=>{
 #[derive(Serialize,Deserialize)]
 #[serde(deny_unknown_fields)]
 pub struct $name {$(pub $field:$ty),*}
 }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub schema: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github: Option<crate::github::Settings>,
    pub workflow: Option<Workflow>,
    pub branch: Branch,
    pub commit: Commit,
    pub release: Release,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    pub integration: Option<String>,
    pub tickets: bool,
    pub merge: Method,
    #[serde(default)]
    pub gitflow: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub routes: Option<crate::gitflow::Routes>,
}
#[derive(Serialize, Deserialize, PartialEq, Clone, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    Squash,
    Merge,
    Rebase,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    pub format: String,
    pub max_subject_length: usize,
    pub body: Body,
    pub scopes: Vec<String>,
    pub types: BTreeMap<String, Bump>,
    #[serde(default)]
    pub lowercase_subject: bool,
    #[serde(default)]
    pub no_trailing_period: bool,
}
policy_struct!(Branch {
    main: String,
    format: String,
    direct_commits: bool
});
#[derive(Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Strategy {
    #[default]
    Manual,
    Milestone,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub initial: String,
    pub tag_format: String,
    pub changelog: bool,
    pub start_after: Option<String>,
    #[serde(default)]
    pub strategy: Strategy,
    pub milestone: Option<u64>,
    #[serde(default)]
    pub required_checks: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<crate::package::Package>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<crate::assets::Recipe>,
}
#[derive(Serialize, Deserialize, PartialEq, Copy, Clone)]
#[serde(rename_all = "lowercase")]
pub enum Body {
    Required,
    Optional,
    Forbidden,
}
#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Copy, Clone, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Bump {
    None,
    Patch,
    Minor,
    Major,
}

pub struct Rules {
    pub policy: Policy,
    header: Regex,
    pub branch: Regex,
    pub tag: Regex,
}

/// The configured name nearest to `word`: a prefix match or at most two edits away.
fn closest<'a>(word: &str, names: impl Iterator<Item = &'a String>) -> Option<&'a str> {
    let word = word.to_ascii_lowercase();
    names
        .filter_map(|n| {
            let d = distance(&word, n);
            let limit = if word.len().min(n.len()) <= 4 { 1 } else { 2 };
            let prefix = word.len() >= 3 && (word.starts_with(n.as_str()) || n.starts_with(&word));
            (d <= limit || prefix).then_some((d, n.as_str()))
        })
        .min()
        .map(|(_, n)| n)
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (prev + usize::from(ca != *cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

fn template(format: &str, fields: &[(&str, &str)]) -> Result<Regex> {
    ensure!(!format.contains(['\n', '\r']), "format must be one line");
    let mut rest = format.to_owned();
    let mut pattern = regex::escape(format);
    for (key, value) in fields {
        let token = format!("{{{key}}}");
        ensure!(
            format.matches(&token).count() == 1,
            "expected one {token} in {format}"
        );
        rest = rest.replace(&token, "");
        pattern = pattern.replace(&regex::escape(&token), &format!("(?P<{key}>{value})"));
    }
    ensure!(
        !rest.contains(['{', '}']),
        "unknown placeholder in {format}"
    );
    Ok(Regex::new(&format!(r"\A{pattern}\z"))?)
}

pub fn stable(s: &str) -> Result<Version> {
    let v = Version::parse(s)?;
    ensure!(
        v.pre.is_empty() && v.build.is_empty(),
        "expected stable X.Y.Z"
    );
    Ok(v)
}

/// The text of each `BREAKING CHANGE:` footer. Any entry means a major bump,
/// so the bump and the release notes always agree. Trailers often follow in
/// their own paragraph, so a marker counts at the start of any body line. Its
/// text may begin on the next line and ends at a blank line or another trailer.
pub fn breaking_notes(msg: &str) -> Vec<String> {
    let marker = |line: &str| {
        ["BREAKING CHANGE:", "BREAKING-CHANGE:"]
            .iter()
            .find_map(|key| line.strip_prefix(key))
            .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
            .map(|rest| rest.trim().to_owned())
    };
    let trailer = |line: &str| {
        line.find(": ")
            .or_else(|| line.find(" #"))
            .is_some_and(|end| {
                end > 0
                    && line[..end]
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-')
            })
    };
    let body = msg.lines().skip(1).collect::<Vec<_>>();
    let mut notes = vec![];
    for (i, line) in body.iter().enumerate() {
        let Some(first) = marker(line) else { continue };
        let following = || body[i + 1..].iter().take_while(|l| !l.trim().is_empty());
        if first.is_empty() && following().next().is_none() {
            continue;
        }
        let rest = following()
            .take_while(|l| marker(l).is_none() && !trailer(l))
            .map(|l| l.trim_end().to_owned());
        let text = std::iter::once(first).chain(rest).collect::<Vec<_>>();
        notes.push(text.join("\n").trim().to_owned());
    }
    notes
}

impl Rules {
    pub fn tickets(&self) -> bool {
        self.policy.workflow.as_ref().is_some_and(|w| w.tickets)
    }

    pub fn gitflow(&self) -> bool {
        self.policy.workflow.as_ref().is_some_and(|w| w.gitflow)
    }
    pub fn check_work(&self, name: &str, msg: &str) -> Result<Bump> {
        let bump = self.check(msg)?;
        if self.gitflow() && !name.starts_with("feature/") {
            let caps = self.header.captures(msg.lines().next().unwrap()).unwrap();
            ensure!(
                !matches!(&caps["type"], "feat" | "breaking") && bump <= Bump::Patch,
                "only stabilization changes on release and hotfix branches"
            );
        }
        Ok(bump)
    }

    pub fn parse(yaml: &str) -> Result<Self> {
        let mut policy: Policy = serde_yaml::from_str(yaml)?;
        let c = &policy.commit;
        ensure!(
            policy.schema == 1 && c.max_subject_length > 0 && !c.types.is_empty(),
            "expected schema 1, positive subject limit and commit types"
        );
        stable(&policy.release.initial)?;
        if let Some(recipe) = &policy.release.assets {
            recipe.validate()?;
        }
        if let Some(pkg) = &policy.release.package {
            pkg.validate()?;
        }
        ensure!(
            policy.release.strategy != Strategy::Milestone
                || policy.release.milestone.is_some_and(|n| n > 0),
            "milestone strategy requires a positive GitHub milestone number"
        );
        ensure!(
            policy
                .release
                .required_checks
                .iter()
                .all(|s| !s.trim().is_empty()),
            "empty check name"
        );
        let name = Regex::new("^[a-zA-Z0-9_-]+$")?;
        ensure!(
            c.types.keys().chain(&c.scopes).all(|s| name.is_match(s)),
            "invalid type or scope name"
        );
        let types = c.types.keys().cloned().collect::<Vec<_>>().join("|");
        let mut fields = vec![("type", types.as_str()), ("subject", r"\S(?:.*\S)?")];
        let scopes = c.scopes.join("|");
        if !scopes.is_empty() {
            fields.push(("scope", &scopes));
        }
        let mut header = template(&c.format, &fields)?;
        if matches!(
            c.format.as_str(),
            "{type}({scope}): {subject}" | "{type}: {subject}"
        ) {
            header = Regex::new(&header.as_str().replacen(": ", "(?P<breaking>!)?: ", 1))?;
        }
        let mut branch_fields = vec![
            ("type", types.as_str()),
            ("description", "[a-z0-9]+(?:-[a-z0-9]+)*"),
        ];
        if let Some(w) = &mut policy.workflow {
            ensure!(
                w.gitflow || w.routes.is_none(),
                "workflow.routes requires Gitflow"
            );
            ensure!(
                !policy.branch.direct_commits,
                "workflow requires direct_commits: false"
            );
            ensure!(
                w.integration.as_ref() != Some(&policy.branch.main),
                "integration and main must differ"
            );
            if w.gitflow {
                let expected = crate::gitflow::routes(&policy.branch.main);
                ensure!(
                    w.routes.as_ref().is_none_or(|routes| routes == &expected),
                    "workflow.routes conflicts with Gitflow. Match branch.main in release and hotfix routes or omit workflow.routes to derive them."
                );
                w.routes = Some(expected);
                ensure!(
                    !policy.branch.main.is_empty()
                        && !policy.branch.main.starts_with('-')
                        && w.integration.as_deref() == Some("develop")
                        && w.merge == Method::Merge,
                    "Gitflow requires a release branch, develop and merge commits"
                );
                let format = if w.tickets {
                    "{type}/{issue}-{description}"
                } else {
                    "{type}/{description}"
                };
                ensure!(policy.branch.format == format, "Gitflow requires {format}");
                branch_fields[0].1 = "feature|release|hotfix";
                branch_fields[1].1 = r"[a-z0-9]+(?:-[a-z0-9]+)*|[0-9]+\.[0-9]+\.[0-9]+";
            }
            if w.tickets {
                branch_fields.push(("issue", "[1-9][0-9]*"));
            }
        }
        if let Some(g) = &policy.github {
            ensure!(
                policy.workflow.as_ref().is_some_and(|w| w.tickets),
                "GitHub integration needs issue numbers in the branch pattern. Enable workflow.tickets."
            );
            ensure!(
                !g.reference_issue || c.body != Body::Forbidden,
                "issue references require commit bodies"
            );
            ensure!(
                !matches!(
                    g.close_on,
                    crate::github::Close::Release | crate::github::Close::MainMerge
                ) || policy.release.strategy != Strategy::Milestone,
                "delayed issue closure would block milestone readiness"
            );
        }
        let branch = template(&policy.branch.format, &branch_fields)?;
        let tag = template(
            &policy.release.tag_format,
            &[("version", r"[0-9]+\.[0-9]+\.[0-9]+")],
        )?;
        Ok(Self {
            policy,
            header,
            branch,
            tag,
        })
    }
    pub fn header_type<'a>(&self, line: &'a str) -> Option<&'a str> {
        Some(self.header.captures(line)?.name("type")?.as_str())
    }
    pub fn header_subject<'a>(&self, line: &'a str) -> Option<&'a str> {
        Some(self.header.captures(line)?.name("subject")?.as_str())
    }
    pub fn check(&self, msg: &str) -> Result<Bump> {
        let mut lines = msg.lines();
        let header = lines.next().context("empty message")?;
        let c = &self.policy.commit;
        let caps = self.header.captures(header).with_context(|| {
            let word: String = header
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
                .collect();
            let suggest = |word: &str| {
                closest(word, c.types.keys())
                    .map(|t| format!(", did you mean {t:?}?"))
                    .unwrap_or_default()
            };
            if let Some((prefix, subject)) = header.split_once(':')
                && matches!(
                    c.format.as_str(),
                    "{type}({scope}): {subject}" | "{type}: {subject}"
                )
            {
                let prefix = prefix.trim_end_matches('!');
                let (kind, scope) = prefix
                    .split_once('(')
                    .map_or((prefix, None), |(k, s)| (k, s.strip_suffix(')')));
                if !c.types.contains_key(kind) {
                    return format!(
                        "type {kind:?} is not in [{}]{}",
                        c.types.keys().cloned().collect::<Vec<_>>().join(", "),
                        suggest(kind)
                    );
                }
                if !c.scopes.is_empty() {
                    let Some(scope) = scope else {
                        return "missing or malformed scope".into();
                    };
                    if !c.scopes.iter().any(|s| s == scope) {
                        return match closest(scope, c.scopes.iter()) {
                            Some(s) => format!("Unknown scope {scope:?}, did you mean {s:?}?"),
                            None => format!(
                                "Unknown scope {scope:?}, use one of {}",
                                c.scopes.join(", ")
                            ),
                        };
                    }
                }
                if subject.trim().is_empty() {
                    return "missing subject".into();
                }
                if !subject.starts_with(' ') {
                    return "missing space after colon".into();
                }
                if subject[1..].trim() != &subject[1..] {
                    return "unexpected whitespace around subject".into();
                }
            }
            let mut err = format!("expected {}, got {header:?}", c.format);
            if !word.is_empty() && !c.types.contains_key(&word) {
                err.push_str(&suggest(&word));
            }
            if let Some(rest) = header[word.len()..].strip_prefix('(')
                && let Some((scope, _)) = rest.split_once(')')
                && !c.scopes.is_empty()
                && !c.scopes.iter().any(|s| s == scope)
            {
                match closest(scope, c.scopes.iter()) {
                    Some(s) => {
                        err.push_str(&format!(". Unknown scope {scope:?}, did you mean {s:?}?"))
                    }
                    None => err.push_str(&format!(
                        ". Unknown scope {scope:?}, use one of {}",
                        c.scopes.join(", ")
                    )),
                }
            }
            err
        })?;
        let subject = &caps["subject"];
        ensure!(
            !c.lowercase_subject || !subject.starts_with(char::is_uppercase),
            "subject must start with a lowercase letter"
        );
        ensure!(
            !c.no_trailing_period || !subject.ends_with('.'),
            "remove trailing period from subject"
        );
        let length = subject.chars().count();
        ensure!(
            length <= c.max_subject_length,
            "subject has {length} characters, {} over the limit of {}",
            length - c.max_subject_length,
            c.max_subject_length
        );
        ensure!(
            lines.next().unwrap_or("").trim().is_empty(),
            "insert a blank line before the body"
        );
        let body = lines.any(|l| !l.trim().is_empty());
        ensure!(body || c.body != Body::Required, "commit body required");
        ensure!(!body || c.body != Body::Forbidden, "commit body forbidden");
        if caps.name("breaking").is_some() || !breaking_notes(msg).is_empty() {
            Ok(Bump::Major)
        } else {
            Ok(c.types[&caps["type"]])
        }
    }
    pub fn check_branch(&self, name: &str) -> Result<()> {
        let b = &self.policy.branch;
        if self.gitflow()
            && let Some(cap) = self.branch.captures(name)
        {
            if &cap["type"] == "release" {
                stable(&cap["description"]).context("release requires X.Y.Z")?;
            } else {
                ensure!(
                    !cap["description"].contains('.'),
                    "use a kebab-case description"
                );
            }
        }
        if let Some(w) = &self.policy.workflow {
            ensure!(
                !matches!(name, "main" | "master" | "dev" | "develop")
                    && w.integration.as_deref() != Some(name),
                "protected branch {name}"
            );
        }
        if name == b.main {
            ensure!(b.direct_commits, "direct commits to {name} disabled")
        } else {
            ensure!(
                self.branch.is_match(name),
                "expected {} with a lowercase kebab-case description",
                b.format
            )
        }
        Ok(())
    }
}

impl Policy {
    /// Human-readable overview of the effective rules.
    pub fn summary(&self) -> String {
        let on = |b: bool| if b { "yes" } else { "no" };
        let c = &self.commit;
        let mut out = vec![
            format!(
                "Branches  {} (main {}, direct commits {})",
                self.branch.format,
                self.branch.main,
                on(self.branch.direct_commits)
            ),
            format!(
                "Commits   {} (subject up to {}, body {})",
                c.format,
                c.max_subject_length,
                serde_json::to_value(c.body)
                    .map_or_else(|_| "?".into(), |v| v.as_str().unwrap_or("?").to_owned())
            ),
            if c.scopes.is_empty() {
                "Scopes    unscoped".to_owned()
            } else {
                format!("Scopes    {}", c.scopes.join(", "))
            },
        ];
        for (i, (types, label)) in [
            (Bump::Major, "major"),
            (Bump::Minor, "minor"),
            (Bump::Patch, "patch"),
            (Bump::None, "none"),
        ]
        .into_iter()
        .filter_map(|(bump, label)| {
            let types: Vec<_> = c
                .types
                .iter()
                .filter(|(_, b)| **b == bump)
                .map(|(t, _)| t.as_str())
                .collect();
            (!types.is_empty()).then(|| (types.join(", "), label))
        })
        .enumerate()
        {
            let head = if i == 0 { "Bumps" } else { "" };
            out.push(format!("{head:<9} {label:<6} {types}"));
        }
        if let Some(w) = &self.workflow {
            out.push(format!(
                "Workflow  {}integration {}, tickets {}",
                if w.gitflow { "gitflow, " } else { "" },
                w.integration.as_deref().unwrap_or(&self.branch.main),
                on(w.tickets)
            ));
        }
        let r = &self.release;
        out.push(format!(
            "Releases  tag {}, initial {}, changelog {}",
            r.tag_format,
            r.initial,
            on(r.changelog)
        ));
        out.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaking_notes_stop_at_the_next_trailer() {
        let notes = |body: &str| breaking_notes(&format!("feat(core): change\n\n{body}"));
        assert_eq!(
            notes("Why\n\nBREAKING CHANGE: use long\nfor areas\n\nRefs #3"),
            ["use long\nfor areas"]
        );
        assert_eq!(notes("BREAKING-CHANGE: use long\r\nRefs #3"), ["use long"]);
        assert_eq!(
            notes("BREAKING CHANGE:\n- one\n- two\nBREAKING CHANGE: three"),
            ["- one\n- two", "three"]
        );
        // Without text it still counts as breaking.
        assert_eq!(notes("BREAKING CHANGE:\nRefs #3"), [""]);
        assert!(notes("No BREAKING CHANGE: here").is_empty());
        assert!(notes("BREAKING CHANGE:").is_empty());
    }

    #[test]
    fn closest_suggests_configured_type() {
        let names: Vec<String> = ["feat", "fix", "docs", "chore", "refactor"]
            .map(String::from)
            .to_vec();
        assert_eq!(closest("feature", names.iter()), Some("feat"));
        assert_eq!(closest("Fixx", names.iter()), Some("fix"));
        assert_eq!(closest("doc", names.iter()), Some("docs"));
        assert_eq!(closest("refactr", names.iter()), Some("refactor"));
        assert_eq!(closest("release", names.iter()), None);
        assert_eq!(closest("wip", names.iter()), None);
    }

    #[test]
    fn long_subject_reports_its_length() {
        let rules = Rules::parse(
            "schema: 1\nbranch: {main: main, format: \"{type}/{description}\", direct_commits: false}\ncommit: {format: \"{type}: {subject}\", max_subject_length: 10, body: optional, scopes: [], types: {feat: minor}}\nrelease: {initial: 0.1.0, tag_format: \"v{version}\", changelog: true, start_after: null}\nworkflow: null\n",
        )
        .unwrap();
        let err = rules.check("feat: twelve chars").err().unwrap().to_string();
        assert_eq!(err, "subject has 12 characters, 2 over the limit of 10");
        assert!(rules.check("feat: ten chars").is_ok());
    }

    #[test]
    fn unknown_scope_gets_a_hint() {
        let rules = Rules::parse(
            "schema: 1\nbranch: {main: main, format: \"{type}/{description}\", direct_commits: false}\ncommit: {format: \"{type}({scope}): {subject}\", max_subject_length: 72, body: optional, scopes: [core, cli, docs], types: {feat: minor}}\nrelease: {initial: 0.1.0, tag_format: \"v{version}\", changelog: true, start_after: null}\nworkflow: null\n",
        )
        .unwrap();
        let err = |m: &str| rules.check(m).err().unwrap().to_string();
        assert!(err("feat(clii): add").ends_with(r#"Unknown scope "clii", did you mean "cli"?"#));
        assert!(
            err("feat(ui): add").ends_with(r#"Unknown scope "ui", use one of core, cli, docs"#)
        );
        assert!(err("feature(core): add").ends_with(r#"did you mean "feat"?"#));
        assert!(rules.check("feat(cli): add").is_ok());
    }

    #[test]
    fn summary_groups_types_by_bump() {
        let mut types = BTreeMap::new();
        types.insert("feat".to_owned(), Bump::Minor);
        types.insert("fix".to_owned(), Bump::Patch);
        types.insert("perf".to_owned(), Bump::Patch);
        types.insert("docs".to_owned(), Bump::None);
        let policy = Policy {
            schema: 1,
            github: None,
            workflow: None,
            branch: Branch {
                main: "main".into(),
                format: "{type}/{description}".into(),
                direct_commits: false,
            },
            commit: Commit {
                format: "{type}: {subject}".into(),
                max_subject_length: 72,
                body: Body::Optional,
                scopes: vec![],
                lowercase_subject: false,
                no_trailing_period: false,
                types,
            },
            release: Release {
                initial: "0.1.0".into(),
                tag_format: "v{version}".into(),
                changelog: true,
                start_after: None,
                strategy: Strategy::Manual,
                milestone: None,
                required_checks: vec![],
                package: None,
                assets: None,
            },
        };
        let text = policy.summary();
        assert!(text.contains("Bumps     minor  feat"));
        assert!(text.contains("          patch  fix, perf"));
        assert!(text.contains("          none   docs"));
        assert!(!text.contains("major"));
        assert!(text.contains("body optional"));
        assert!(text.contains("Scopes    unscoped"));
    }
}
