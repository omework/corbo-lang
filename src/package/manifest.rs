//! Deliberately bounded package.toml dialect, matching the reference manifest.
use super::PackageError;
use std::{collections::BTreeMap, path::Path};
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dependency {
    Path(String),
    Git { url: String, rev: String },
}
/// Source resolution stays independent of the build system selected at that root.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectOptions {
    pub build: Option<ProjectKind>,
    pub subdir: Option<String>,
    /// An omitted selection requires exactly one consumable library.
    pub targets: Vec<String>,
    pub cmake: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectKind {
    Corbo,
    CMake,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub binary: Option<String>,
    pub dependencies: BTreeMap<String, Dependency>,
    pub projects: BTreeMap<String, ProjectOptions>,
}
pub fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && s.bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_alphabetic() || b == b'_' || (i > 0 && b.is_ascii_digit()))
}
pub fn binary_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        && s.bytes().any(|b| b.is_ascii_alphanumeric() || b == b'_')
}
/// Cursor for the single-line manifest dialect. Commas and brackets in
/// quoted paths and option values are data, never field separators.
struct Fields<'a>(&'a str);

impl<'a> Fields<'a> {
    fn take(&mut self, prefix: char) -> bool {
        self.0 = self.0.trim_start();
        if let Some(rest) = self.0.strip_prefix(prefix) {
            self.0 = rest;
            return true;
        }
        false
    }

    fn expect(&mut self, prefix: char) -> Result<(), String> {
        if self.take(prefix) {
            Ok(())
        } else {
            Err(format!("expected '{prefix}'"))
        }
    }

    fn key(&mut self) -> Result<&'a str, String> {
        let input = self.0.trim_start();
        let end = input
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(input.len());
        let (key, rest) = input.split_at(end);
        if !identifier(key) {
            return Err("expected a manifest key".into());
        }
        self.0 = rest;
        self.expect('=')?;
        Ok(key)
    }

    fn string(&mut self) -> Result<String, String> {
        let quote = if self.take('"') {
            '"'
        } else if self.take('\'') {
            '\''
        } else {
            return Err("expected quoted value".into());
        };
        let (value, rest) = self
            .0
            .split_once(quote)
            .ok_or("expected terminated string")?;
        if value.is_empty()
            || value
                .bytes()
                .any(|c| c < 32 || (quote == '"' && c == b'\\'))
        {
            return Err("expected nonempty string without control characters or escapes".into());
        }
        self.0 = rest;
        Ok(value.into())
    }

    fn targets(&mut self) -> Result<Vec<String>, String> {
        self.expect('[')?;
        let mut targets = Vec::new();
        loop {
            let name = self
                .string()
                .map_err(|_| "targets must be a nonempty array of quoted names")?;
            if !name.split("::").all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_+-.".contains(&c))
            }) || matches!(
                name.as_str(),
                "debug" | "optimized" | "general" | "PRIVATE" | "PUBLIC" | "INTERFACE"
            ) {
                return Err(format!("invalid CMake target {name:?}"));
            }
            if targets.contains(&name) {
                return Err(format!("duplicate CMake target {name:?}"));
            }
            targets.push(name);
            if self.take(']') {
                return Ok(targets);
            }
            self.expect(',')?;
        }
    }

    fn cache_variables(&mut self) -> Result<BTreeMap<String, String>, String> {
        self.expect('{')?;
        let mut vars = BTreeMap::new();
        loop {
            let key = self.key()?;
            if key.starts_with("CMAKE_") || key.starts_with("CORBO_") {
                return Err(format!("{key} is reserved for the build toolchain"));
            }
            self.0 = self.0.trim_start();
            let value = if let Some(rest) = self.0.strip_prefix("true") {
                self.0 = rest;
                "ON".to_string()
            } else if let Some(rest) = self.0.strip_prefix("false") {
                self.0 = rest;
                "OFF".to_string()
            } else {
                self.string()?
            };
            if vars.insert(key.to_string(), value).is_some() {
                return Err(format!("duplicate CMake variable {key}"));
            }
            if self.take('}') {
                return Ok(vars);
            }
            self.expect(',')?;
        }
    }
}

fn pairs(
    text: &str,
    mut project: Option<&mut ProjectOptions>,
) -> Result<BTreeMap<String, String>, String> {
    let mut fields = Fields(text);
    let mut result = BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    loop {
        let key = fields.key()?;
        if !seen.insert(key) {
            return Err(format!("duplicate key {key}"));
        }
        match (key, project.as_deref_mut()) {
            ("build", Some(options)) => {
                options.build = Some(match fields.string()?.as_str() {
                    "cmake" => ProjectKind::CMake,
                    "corbo" => ProjectKind::Corbo,
                    _ => return Err("build must be 'corbo' or 'cmake'".into()),
                })
            }
            ("subdir", Some(options)) => {
                let dir = fields.string()?;
                if !Path::new(&dir).components().all(|part| {
                    matches!(
                        part,
                        std::path::Component::Normal(_) | std::path::Component::CurDir
                    )
                }) {
                    return Err("subdir must stay inside the dependency".into());
                }
                options.subdir = Some(dir);
            }
            ("targets", Some(options)) => options.targets = fields.targets()?,
            ("cmake", Some(options)) => options.cmake = fields.cache_variables()?,
            _ => {
                result.insert(key.to_string(), fields.string()?);
            }
        }
        if fields.0.trim().is_empty() {
            return Ok(result);
        }
        fields.expect(',')?;
    }
}

fn uncomment(text: &str) -> &str {
    let mut quote = None;
    for (i, c) in text.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '#' => return &text[..i],
            _ => {}
        }
    }
    text
}
impl Manifest {
    pub fn read(path: &Path) -> Result<Self, PackageError> {
        let text = std::fs::read_to_string(path).map_err(|e| PackageError::io(path, e))?;
        Self::parse(path, &text)
    }
    pub fn parse(path: &Path, text: &str) -> Result<Self, PackageError> {
        let mut result = Self {
            name: String::new(),
            binary: None,
            dependencies: BTreeMap::new(),
            projects: BTreeMap::new(),
        };
        let mut section = "";
        let mut seen = std::collections::BTreeSet::new();
        for (number, line) in text.lines().enumerate() {
            let error = |s: String| PackageError {
                path: path.to_owned(),
                line: number + 1,
                column: 1,
                diagnostic: {
                    use crate::diagnostics::{Diagnostic, DiagnosticCode, SourceLocation};
                    let start = text
                        .split_inclusive('\n')
                        .take(number)
                        .map(|s| s.chars().count())
                        .sum::<usize>();
                    let span = crate::ast::Span {
                        start,
                        end: start + line.chars().count(),
                        line: number + 1,
                        column: 1,
                    };
                    let at = SourceLocation {
                        path: path.to_owned(),
                        span,
                        source: Some(text.into()),
                    };
                    Some(Box::new(Diagnostic::new(
                        DiagnosticCode::E0001,
                        at,
                        s.clone(),
                    )))
                },
                message: s,
            };
            let line = uncomment(line).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                if !matches!(line, "[package]" | "[dependencies]" | "[bin]") || !seen.insert(line) {
                    return Err(error(format!("unknown or duplicate section {line}")));
                }
                section = line;
                continue;
            }
            if section == "[dependencies]" {
                let (name, table) = line.split_once('=').ok_or_else(|| {
                    error(
                        "expected dependency = { path = '...' } or { git = '...', rev = '...' }"
                            .into(),
                    )
                })?;
                let name = name.trim();
                if !identifier(name) || matches!(name, "std" | "runtime") {
                    return Err(error("invalid/reserved dependency name".into()));
                }
                let table = table.trim();
                let table = table
                    .strip_prefix('{')
                    .and_then(|s| s.strip_suffix('}'))
                    .ok_or_else(|| error("expected inline dependency table".into()))?;
                let mut project = ProjectOptions::default();
                let p = pairs(table, Some(&mut project)).map_err(error)?;
                if project != ProjectOptions::default() {
                    result.projects.insert(name.into(), project);
                }
                let dependency = if p.len() == 1 && p.contains_key("path") {
                    Dependency::Path(p["path"].clone())
                } else if p.len() == 2 && p.contains_key("git") && p.contains_key("rev") {
                    let rev = &p["rev"];
                    if !matches!(rev.len(), 40 | 64) || !rev.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        return Err(error(
                            "Git rev must be a full 40- or 64-digit commit hash".into(),
                        ));
                    }
                    Dependency::Git {
                        url: p["git"].clone(),
                        rev: rev.to_ascii_lowercase(),
                    }
                } else {
                    return Err(error(
                        "dependency must contain path only, or git and rev".into(),
                    ));
                };
                if result
                    .dependencies
                    .insert(name.into(), dependency)
                    .is_some()
                {
                    return Err(error(format!("duplicate dependency {name}")));
                }
            } else {
                let p = pairs(line, None).map_err(error)?;
                if p.len() != 1 || !p.contains_key("name") {
                    return Err(error(
                        "only name is supported in [package] and [bin]".into(),
                    ));
                }
                let name = &p["name"];
                match section {
                    "[package]"
                        if result.name.is_empty()
                            && identifier(name)
                            && !matches!(name.as_str(), "std" | "runtime") =>
                    {
                        result.name = name.clone()
                    }
                    "[bin]" if result.binary.is_none() && binary_name(name) => {
                        result.binary = Some(name.clone())
                    }
                    _ => return Err(error("invalid, duplicate or misplaced name".into())),
                }
            }
        }
        if result.name.is_empty() {
            return Err(PackageError::new(path, "[package].name is required"));
        }
        if result.dependencies.contains_key(&result.name) {
            return Err(PackageError::new(
                path,
                "a package cannot depend on its own name",
            ));
        }
        Ok(result)
    }
}
