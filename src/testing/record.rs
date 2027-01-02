use std::{fmt, io, path::Path, time::SystemTime};

use serde::{Deserialize, Serialize};

#[cfg(doc)]
use super::replay;
use super::{DfsStatus, Exploration, SchedulerMode};

const ENGINE: &str = "shuttle=0.9.10;engine=0.1.8;std=0.1.5;schedulers=0.1.1";
const FORMAT: u32 = 5;

/// A payload-free, versioned execution record. Use [`replay`] to run it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    format: u32,
    engine: String,
    #[serde(deserialize_with = "deserialize_scheduler")]
    pub(super) scheduler: SchedulerMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) dfs_status: Option<DfsStatus>,
    pub(super) seed: u64,
    pub(super) iterations: usize,
    pub(super) iteration: usize,
    pub(super) max_steps: usize,
    pub(super) wall_epoch: SystemTime,
    pub(super) data_seed: u64,
    pub(super) steps: Vec<Option<usize>>,
}

impl Replay {
    pub(super) fn new(exploration: Exploration) -> Self {
        Self {
            format: FORMAT,
            engine: ENGINE.into(),
            scheduler: exploration.scheduler,
            dfs_status: None,
            seed: exploration.config.seed,
            iterations: exploration.config.iterations,
            iteration: 0,
            max_steps: exploration.config.max_steps,
            wall_epoch: exploration.config.wall_epoch,
            data_seed: 0,
            steps: Vec::new(),
        }
    }

    /// The original exploration scheduler, including any mode-specific bound.
    pub fn scheduler(&self) -> SchedulerMode {
        self.scheduler
    }

    /// Coverage of the original `Dfs` or `DfsPrefix` check. Absent for other
    /// modes and for a DFS check that found a failing schedule.
    pub fn dfs_status(&self) -> Option<DfsStatus> {
        self.dfs_status
    }

    /// The configured exploration seed.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// The configured limit on the number of executions.
    pub fn iterations(&self) -> usize {
        self.iterations
    }

    /// The one-based iteration in the original exploration.
    pub fn iteration(&self) -> usize {
        self.iteration
    }

    /// The scheduling step limit for this execution.
    pub fn max_steps(&self) -> usize {
        self.max_steps
    }

    /// The number of scheduling steps in this execution: each task choice and
    /// each random draw. A DFS tree has one level per task choice.
    pub fn steps(&self) -> usize {
        self.steps.len()
    }

    /// What [`crate::time::wall_now`] reported at the start of the execution.
    pub fn wall_epoch(&self) -> SystemTime {
        self.wall_epoch
    }

    /// The exact pinned scheduling engine and component versions.
    pub fn engine(&self) -> &str {
        &self.engine
    }

    /// Saves scheduling metadata only; no state or panic payload is serialized.
    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
        std::fs::write(path, bytes)
    }

    /// Loads a record. Invalid data errors identify incompatible metadata.
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        #[derive(Deserialize)]
        struct Header {
            format: u32,
        }

        let bytes = std::fs::read(path)?;
        let header: Header = serde_json::from_slice(&bytes).map_err(invalid_replay)?;
        validate_format(header.format)?;
        let record: Self = serde_json::from_slice(&bytes).map_err(invalid_replay)?;
        record.validate()?;
        Ok(record)
    }

    pub(super) fn assert_valid(&self) {
        let validation = self.validate();
        assert!(validation.is_ok(), "{validation:?}");
    }

    fn validate(&self) -> io::Result<()> {
        validate_format(self.format)?;
        if self.engine != ENGINE {
            return Err(invalid_replay(format_args!(
                "engine is {:?}, expected {ENGINE:?}",
                self.engine
            )));
        }
        if self.iterations == 0 {
            return Err(invalid_replay("iterations must be nonzero"));
        }
        if !(1..=self.iterations).contains(&self.iteration) {
            return Err(invalid_replay(format_args!(
                "iteration is {}, expected 1..={}",
                self.iteration, self.iterations
            )));
        }
        if self.max_steps == 0 {
            return Err(invalid_replay("max_steps must be nonzero"));
        }
        if let SchedulerMode::Pct { depth: 0 } = self.scheduler {
            return Err(invalid_replay("scheduler.pct.depth must be nonzero"));
        }
        if self.dfs_status.is_some() && !self.scheduler.is_dfs() {
            return Err(invalid_replay("dfs_status requires a DFS scheduler"));
        }
        if self.dfs_status == Some(DfsStatus::IterationLimit) && self.iteration != self.iterations {
            return Err(invalid_replay(
                "dfs_status iteration_limit requires the final iteration",
            ));
        }
        if !matches!(self.steps.first(), Some(Some(_))) {
            return Err(invalid_replay("steps must start with a task choice"));
        }
        Ok(())
    }
}

fn deserialize_scheduler<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<SchedulerMode, D::Error> {
    SchedulerMode::deserialize(deserializer)
        .map_err(|error| serde::de::Error::custom(format_args!("scheduler: {error}")))
}

fn validate_format(format: u32) -> io::Result<()> {
    if format != FORMAT {
        return Err(invalid_replay(format_args!(
            "format is {format}, expected {FORMAT}"
        )));
    }
    Ok(())
}

fn invalid_replay(message: impl fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("invalid adamantium::testing replay: {message}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_comment(line: &str) -> &str {
        let mut quote = None;
        let mut escaped = false;
        for (index, ch) in line.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match quote {
                Some('"') if ch == '\\' => escaped = true,
                Some(open) if ch == open => quote = None,
                Some(_) => {}
                None if ch == '"' || ch == '\'' => quote = Some(ch),
                None if ch == '#' => return line.get(..index).unwrap_or(line),
                None => {}
            }
        }
        line
    }

    fn quoted_string(value: &str) -> Option<&str> {
        let value = value.trim();
        value
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .or_else(|| {
                value
                    .strip_prefix('\'')
                    .and_then(|rest| rest.strip_suffix('\''))
            })
    }

    fn inline_table_version(value: &str) -> Option<&str> {
        let body = value.trim().strip_prefix('{')?.strip_suffix('}')?;
        let mut quote = None;
        let mut escaped = false;
        let mut depth = 0usize;
        let mut start = 0usize;
        let mut entries = Vec::new();

        for (index, ch) in body.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match quote {
                Some('"') if ch == '\\' => escaped = true,
                Some(open) if ch == open => quote = None,
                Some(_) => {}
                None if ch == '"' || ch == '\'' => quote = Some(ch),
                None if ch == '[' || ch == '{' => depth = depth.saturating_add(1),
                None if ch == ']' || ch == '}' => depth = depth.saturating_sub(1),
                None if ch == ',' && depth == 0 => {
                    entries.push(body.get(start..index)?);
                    start = index.saturating_add(1);
                }
                None => {}
            }
        }
        entries.push(body.get(start..)?);

        for entry in entries {
            if let Some((key, val)) = entry.split_once('=')
                && key.trim() == "version"
            {
                return quoted_string(val);
            }
        }
        None
    }

    fn manifest_entries(manifest: &str) -> impl Iterator<Item = (&str, &str, &str)> {
        let mut section = "";
        manifest.lines().filter_map(move |raw_line| {
            let line = strip_comment(raw_line).trim();
            if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = header.trim();
                return None;
            }
            let (key, value) = line.split_once('=')?;
            Some((section, key.trim(), value.trim()))
        })
    }

    fn pinned_dependency_version<'a>(
        manifest: &'a str,
        crate_name: &str,
    ) -> Result<&'a str, String> {
        let mut found = None;
        for (section, key, value) in manifest_entries(manifest) {
            let version = if section == "dependencies" {
                if key == crate_name {
                    quoted_string(value).or_else(|| inline_table_version(value))
                } else if key
                    .strip_prefix(crate_name)
                    .and_then(|rest| rest.trim_start().strip_prefix('.'))
                    .is_some_and(|field| field.trim() == "version")
                {
                    quoted_string(value)
                } else {
                    None
                }
            } else if section
                .strip_prefix("dependencies")
                .and_then(|rest| rest.trim_start().strip_prefix('.'))
                .is_some_and(|sub| {
                    let sub = sub.trim();
                    quoted_string(sub).unwrap_or(sub) == crate_name
                })
                && key == "version"
            {
                quoted_string(value)
            } else {
                None
            };

            if let Some(version) = version
                && found.replace(version).is_some()
            {
                return Err(format!(
                    "multiple [dependencies] versions found for `{crate_name}`"
                ));
            }
        }

        let raw = found.ok_or_else(|| format!("missing `{crate_name}` in [dependencies]"))?;
        raw.strip_prefix('=').ok_or_else(|| {
            format!("`{crate_name}` must be pinned with `=` in Cargo.toml, found {raw:?}")
        })
    }

    fn engine_from_manifest(manifest: &str) -> Result<String, String> {
        let shuttle = pinned_dependency_version(manifest, "shuttle")?;
        let engine = pinned_dependency_version(manifest, "shuttle-engine")?;
        let std = pinned_dependency_version(manifest, "shuttle-std")?;
        let schedulers = pinned_dependency_version(manifest, "shuttle-schedulers")?;
        Ok(format!(
            "shuttle={shuttle};engine={engine};std={std};schedulers={schedulers}"
        ))
    }

    #[test]
    fn engine_matches_cargo_toml_pins() -> Result<(), String> {
        let manifest = include_str!("../../Cargo.toml");
        let expected = engine_from_manifest(manifest)?;
        assert_eq!(
            ENGINE, expected,
            "src/testing/record.rs ENGINE must match the Shuttle pins in Cargo.toml"
        );
        Ok(())
    }

    fn matrix_field<'a>(row: &[&'a str], key: &str) -> Option<&'a str> {
        row.iter().find_map(|line| {
            let line = line
                .strip_prefix("- ")
                .or_else(|| line.strip_prefix("  "))?;
            let (name, value) = line.split_once(':')?;
            (name.trim_end() == key).then(|| value.trim())
        })
    }

    fn ci_floor_toolchain(workflow: &str) -> Result<&str, String> {
        let mut block: Vec<_> = workflow
            .lines()
            .map(|line| strip_comment(line).trim_end())
            .filter(|line| !line.is_empty())
            .collect();
        // Descend one two-space block at a time so another job can't supply the floor.
        for key in ["jobs:", "rust:", "strategy:", "matrix:", "include:"] {
            let mut lines = block.into_iter();
            if !lines.any(|line| line == key) {
                return Err(format!("ci.yml Rust matrix is missing `{key}`"));
            }
            block = lines.map_while(|line| line.strip_prefix("  ")).collect();
        }

        let mut floors = block
            .chunk_by(|_, line| !line.starts_with("- "))
            .filter(|row| matrix_field(row, "floor") == Some("true"));
        let row = floors
            .next()
            .ok_or("ci.yml Rust matrix has no `floor: true` row")?;
        if floors.next().is_some() {
            return Err("ci.yml Rust matrix has multiple `floor: true` rows".into());
        }
        let value = matrix_field(row, "toolchain").ok_or("ci.yml floor row has no toolchain")?;
        Ok(quoted_string(value).unwrap_or(value))
    }

    fn major_minor(version: &str) -> Result<(u32, u32), String> {
        let parts = version
            .split('.')
            .map(str::parse)
            .collect::<Result<Vec<u32>, _>>();
        match parts.as_deref() {
            Ok([major, minor] | [major, minor, _]) => Ok((*major, *minor)),
            _ => Err(format!(
                "expected a major.minor[.patch] version, found {version:?}"
            )),
        }
    }

    fn workspace_version(manifest: &str) -> Result<&str, String> {
        // Cargo moves inherited workspace fields into [package] when packaging the crate.
        manifest_entries(manifest)
            .find_map(|entry| match entry {
                ("workspace.package" | "package", "version", value) => quoted_string(value),
                _ => None,
            })
            .ok_or_else(|| "missing version in Cargo.toml".into())
    }

    fn fence_delimiter(line: &str) -> Option<(u8, usize, &str)> {
        let trimmed = line.trim_start();
        let marker = *trimmed.as_bytes().first()?;
        if marker != b'`' && marker != b'~' {
            return None;
        }
        let count = trimmed.bytes().take_while(|&b| b == marker).count();
        (count >= 3).then(|| (marker, count, trimmed.get(count..).unwrap_or("")))
    }

    fn is_dependency_section(section: &str) -> bool {
        section.is_empty()
            || matches!(
                section,
                "dependencies"
                    | "dev-dependencies"
                    | "build-dependencies"
                    | "workspace.dependencies"
            )
            || section.ends_with(".dependencies")
            || section.ends_with(".dev-dependencies")
            || section.ends_with(".build-dependencies")
    }

    fn is_dependency_subtable(section: &str, crate_name: &str) -> bool {
        section.rsplit_once('.').is_some_and(|(parent, sub)| {
            let parent = parent.trim_end();
            let sub = sub.trim();
            !parent.is_empty()
                && is_dependency_section(parent)
                && quoted_string(sub).unwrap_or(sub) == crate_name
        })
    }

    fn check_testing_guide_versions(guide: &str, expected: &str) -> Result<usize, String> {
        let mut fence: Option<(u8, usize)> = None;
        let mut in_toml = false;
        let mut section = "";
        let mut checked = 0usize;

        for (line_number, raw_line) in guide.lines().enumerate() {
            if let Some((marker, count, rest)) = fence_delimiter(raw_line) {
                match fence {
                    Some((open_marker, open_count))
                        if marker == open_marker
                            && count >= open_count
                            && rest.trim().is_empty() =>
                    {
                        fence = None;
                        in_toml = false;
                        section = "";
                        continue;
                    }
                    None if marker != b'`' || !rest.contains('`') => {
                        fence = Some((marker, count));
                        in_toml = rest
                            .trim_start()
                            .split(|ch: char| ch.is_whitespace() || ch == ',')
                            .next()
                            .is_some_and(|lang| lang.eq_ignore_ascii_case("toml"));
                        section = "";
                        continue;
                    }
                    _ => {}
                }
            }
            if !in_toml {
                continue;
            }

            let line = strip_comment(raw_line).trim();
            if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = header.trim();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            let line_no = line_number.saturating_add(1);

            let version = if is_dependency_section(section)
                && quoted_string(key).unwrap_or(key) == "adamantium"
            {
                Some(
                    quoted_string(value)
                        .or_else(|| inline_table_version(value))
                        .ok_or_else(|| {
                            format!(
                                "docs/testing.md:{line_no} `adamantium` dependency has no version string, expected {expected:?}"
                            )
                        })?,
                )
            } else if is_dependency_section(section)
                && key.split_once('.').is_some_and(|(name, field)| {
                    let name = name.trim();
                    quoted_string(name).unwrap_or(name) == "adamantium" && field.trim() == "version"
                })
            {
                Some(quoted_string(value).ok_or_else(|| {
                    format!(
                        "docs/testing.md:{line_no} `adamantium.version` is not a quoted string, expected {expected:?}"
                    )
                })?)
            } else if is_dependency_subtable(section, "adamantium") && key == "version" {
                Some(quoted_string(value).ok_or_else(|| {
                    format!(
                        "docs/testing.md:{line_no} `adamantium` dependency version is not a quoted string, expected {expected:?}"
                    )
                })?)
            } else {
                None
            };

            if let Some(found) = version {
                if found != expected {
                    return Err(format!(
                        "docs/testing.md:{line_no} `adamantium` dependency version is {found:?}, expected {expected:?}"
                    ));
                }
                checked = checked.saturating_add(1);
            }
        }

        if checked == 0 {
            return Err(format!(
                "docs/testing.md has no `adamantium` dependency version lines (expected {expected:?})"
            ));
        }
        Ok(checked)
    }

    #[test]
    fn readme_and_ci_floor_match_rust_version() -> Result<(), String> {
        // Cargo moves inherited workspace fields into [package] when packaging the crate.
        let version = manifest_entries(include_str!("../../Cargo.toml"))
            .find_map(|entry| match entry {
                ("workspace.package" | "package", "rust-version", value) => quoted_string(value),
                _ => None,
            })
            .ok_or("missing rust-version in Cargo.toml")?;
        let requirement = format!("Adamantium requires Rust {version} or later.");
        assert!(
            include_str!("../../README.md")
                .lines()
                .any(|line| line.trim() == requirement),
            "README.md must state `{requirement}` to match Cargo.toml"
        );

        let toolchain = ci_floor_toolchain(include_str!("../../.github/workflows/ci.yml"))?;
        assert_eq!(
            major_minor(toolchain)?,
            major_minor(version)?,
            "ci.yml floor toolchain {toolchain} must match Cargo.toml rust-version {version}"
        );
        Ok(())
    }

    #[test]
    fn testing_guide_dependency_versions_match_workspace() -> Result<(), String> {
        let version = workspace_version(include_str!("../../Cargo.toml"))?;
        let (major, minor) = major_minor(version)?;
        let expected = format!("{major}.{minor}");
        let checked =
            check_testing_guide_versions(include_str!("../../docs/testing.md"), &expected)?;
        assert!(
            checked >= 2,
            "docs/testing.md should list both `adamantium` dependency lines (expected {expected:?}, found {checked})"
        );
        Ok(())
    }

    #[test]
    fn testing_guide_dependency_version_check_rejects_drift_and_missing_lines() -> Result<(), String>
    {
        assert_eq!(
            workspace_version(
                "[workspace.package]\nversion = \"0.6.1\"\n[package]\nversion.workspace = true\n"
            )?,
            "0.6.1"
        );
        assert_eq!(
            workspace_version("[package]\nname = \"adamantium\"\nversion = \"0.6.1\"\n")?,
            "0.6.1"
        );

        let valid = "\
```toml
[dependencies]
adamantium = \"0.6\" # comment
adamantium-extra = \"0.1\"

[dev-dependencies]
adamantium = { features = [\"deterministic\"], version = '0.6' }
```
";
        assert_eq!(check_testing_guide_versions(valid, "0.6")?, 2);

        let stale_plain = "```toml\n[dependencies]\nadamantium = \"0.5\"\n```\n";
        let error = check_testing_guide_versions(stale_plain, "0.6").unwrap_err();
        assert!(error.contains("docs/testing.md:3"), "{error}");
        assert!(error.contains("\"0.6\""), "{error}");

        let stale_table = "```toml\n[dev-dependencies]\nadamantium = { version = \"0.5\", features = [\"deterministic\"] }\n```\n";
        let error = check_testing_guide_versions(stale_table, "0.6").unwrap_err();
        assert!(error.contains("docs/testing.md:3"), "{error}");
        assert!(error.contains("\"0.6\""), "{error}");

        let missing_version =
            "```toml\n[dev-dependencies]\nadamantium = { features = [\"deterministic\"] }\n```\n";
        let error = check_testing_guide_versions(missing_version, "0.6").unwrap_err();
        assert!(error.contains("docs/testing.md:3"), "{error}");
        assert!(error.contains("\"0.6\""), "{error}");

        let empty = "```toml\n[dependencies]\ntokio = \"1\"\n```\n";
        let error = check_testing_guide_versions(empty, "0.6").unwrap_err();
        assert!(error.contains("docs/testing.md"), "{error}");
        assert!(error.contains("\"0.6\""), "{error}");
        Ok(())
    }

    #[test]
    fn testing_guide_sample_replay_matches_engine() -> Result<(), String> {
        let guide = include_str!("../../docs/testing.md");
        let mut checked = 0usize;
        for (line_number, line) in guide.lines().enumerate() {
            let Some(rest) = line.strip_prefix("adamantium::testing ") else {
                continue;
            };
            let Some((_, json)) = rest.split_once(": ") else {
                continue;
            };
            if !json.starts_with('{') {
                continue;
            }
            let line_no = line_number.saturating_add(1);
            let replay: Replay = serde_json::from_str(json).map_err(|error| {
                format!("docs/testing.md:{line_no} sample replay failed to parse: {error}")
            })?;
            assert_eq!(
                replay.engine(),
                ENGINE,
                "docs/testing.md:{line_no} sample replay engine must match src/testing/record.rs ENGINE"
            );
            replay.validate().map_err(|error| {
                format!("docs/testing.md:{line_no} sample replay failed validation: {error}")
            })?;
            checked = checked.saturating_add(1);
        }
        assert!(
            checked > 0,
            "docs/testing.md has no sample `adamantium::testing` replay JSON line to check"
        );
        Ok(())
    }

    #[test]
    fn engine_parser_handles_manifest_forms_and_rejects_unpinned_versions() -> Result<(), String> {
        let packaged = r#"
[dev-dependencies]
shuttle = "=9.9.9"

[dependencies]
shuttle = { optional = true, features = ["a", "b"], version = "=1.2.3" } # inline comment
shuttle-engine = "=4.5.6"
shuttle-std.version = "=7.8.9"

[dependencies.shuttle-schedulers]
optional = true
version = "=0.1.2"
"#;
        assert_eq!(
            engine_from_manifest(packaged)?,
            "shuttle=1.2.3;engine=4.5.6;std=7.8.9;schedulers=0.1.2"
        );

        let unpinned = r#"
[dependencies]
shuttle = { version = "0.9.10", optional = true }
shuttle-engine = { version = "=0.1.8", optional = true }
shuttle-std = { version = "=0.1.5", optional = true }
shuttle-schedulers = { version = "=0.1.1", optional = true }
"#;
        let error = engine_from_manifest(unpinned).unwrap_err();
        assert!(error.contains("pinned with `=`"), "{error}");

        let missing = r#"
[dependencies]
shuttle = "=0.9.10"
"#;
        let error = engine_from_manifest(missing).unwrap_err();
        assert!(error.contains("missing `shuttle-engine`"), "{error}");
        Ok(())
    }
}
