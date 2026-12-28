//! Source-backed diagnostics are built at stage boundaries on failure only.
mod catalog;
mod render;
mod stages;
pub(crate) mod typing;
use crate::{
    ast::{NodeId, Span},
    package::{PackageError, SourceMap},
};
pub use catalog::{CompilationStage, DiagnosticCode};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Information,
    Hint,
}
impl Severity {
    pub fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Information => "information",
            Self::Hint => "hint",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLocation {
    pub path: PathBuf,
    pub span: Span,
    pub source: Option<Arc<str>>,
}
impl SourceLocation {
    pub fn json(&self) -> Value {
        let s = self.span;
        json!({"file":self.path,"line":s.line,"column":s.column,"start":s.start,"end":s.end})
    }
    pub fn text(&self) -> Option<String> {
        let span = self.span;
        Some(
            self.source
                .as_ref()?
                .chars()
                .skip(span.start)
                .take(span.end.saturating_sub(span.start))
                .collect(),
        )
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub location: SourceLocation,
    pub message: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applicability {
    Automatic,
    RequiresReview,
    Illustrative,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    pub location: SourceLocation,
    pub replacement: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub message: String,
    pub applicability: Applicability,
    pub edits: Vec<TextEdit>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub severity: Severity,
    pub stage: CompilationStage,
    pub message: String,
    pub primary: Label,
    pub secondary: Vec<Label>,
    pub notes: Vec<String>,
    pub suggestions: Vec<Suggestion>,
}
impl std::ops::Deref for Diagnostic {
    type Target = SourceLocation;
    fn deref(&self) -> &Self::Target {
        &self.primary.location
    }
}
impl Diagnostic {
    pub(crate) fn new(
        code: DiagnosticCode,
        location: SourceLocation,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            severity: Severity::Error,
            stage: code.stage(),
            message: message.into(),
            primary: Label {
                location,
                message: String::new(),
            },
            secondary: vec![],
            notes: vec![],
            suggestions: vec![],
        }
    }
    pub(crate) fn at(
        map: &SourceMap,
        node: NodeId,
        span: Span,
        code: DiagnosticCode,
        message: impl Into<String>,
        fallback: &Path,
    ) -> Self {
        let file = map.source(node);
        Self::new(
            code,
            SourceLocation {
                path: file.map_or(fallback, |f| &f.path).to_owned(),
                span,
                source: file.map(|f| f.text.clone()),
            },
            message,
        )
    }
    pub(crate) fn related(
        &mut self,
        map: &SourceMap,
        node: NodeId,
        span: Span,
        message: impl Into<String>,
    ) {
        if let Some(file) = map.source(node) {
            let label = Label {
                location: SourceLocation {
                    path: file.path.clone(),
                    span,
                    source: Some(file.text.clone()),
                },
                message: message.into(),
            };
            if label.location != self.primary.location && !self.secondary.contains(&label) {
                self.secondary.push(label)
            }
        }
    }
    pub(crate) fn help(&mut self, text: impl Into<String>) {
        self.suggestions.push(Suggestion {
            message: text.into(),
            applicability: Applicability::Illustrative,
            edits: vec![],
        });
    }
    pub(crate) fn edit(
        &mut self,
        applicability: Applicability,
        message: String,
        replacement: String,
    ) {
        self.suggestions.push(Suggestion {
            message,
            applicability,
            edits: vec![TextEdit {
                location: self.primary.location.clone(),
                replacement,
            }],
        });
    }
    pub fn json(&self) -> Value {
        let label = |l: &Label| json!({"location":l.location.json(),"message":l.message});
        json!({"code":self.code.id(),"severity":self.severity.name(),"stage":self.stage.name(),"message":self.message,
            "primary":label(&self.primary),"secondary":self.secondary.iter().map(label).collect::<Vec<_>>(),
            "notes":self.notes,"suggestions":self.suggestions.iter().map(|s|json!({"message":s.message,
            "applicability":match s.applicability{Applicability::Automatic=>"automatic",Applicability::RequiresReview=>"review",Applicability::Illustrative=>"illustrative"},
            "edits":s.edits.iter().map(|e|json!({"location":e.location.json(),"replacement":e.replacement})).collect::<Vec<_>>() })).collect::<Vec<_>>()})
    }
    pub(crate) fn native(e: PackageError) -> Self {
        let mut d = Self::new(
            DiagnosticCode::E0901,
            SourceLocation {
                path: e.path,
                span: Span {
                    line: 1,
                    column: 1,
                    ..Span::default()
                },
                source: None,
            },
            e.message,
        );
        d.help("Check the configured C++ compiler, target SDK and linked libraries. Use corboc emit-cpp to inspect the generated source.");
        d
    }
}
impl From<PackageError> for Diagnostic {
    fn from(e: PackageError) -> Self {
        if let Some(d) = e.diagnostic {
            return *d;
        }
        Self::new(
            DiagnosticCode::E0001,
            SourceLocation {
                path: e.path,
                span: Span {
                    line: e.line,
                    column: e.column,
                    ..Span::default()
                },
                source: None,
            },
            e.message,
        )
    }
}
pub fn ordered(mut errors: Vec<Diagnostic>) -> Vec<Diagnostic> {
    errors.sort_by(|a, b| {
        (&a.path, a.span.line, a.span.column, a.code, &a.message).cmp(&(
            &b.path,
            b.span.line,
            b.span.column,
            b.code,
            &b.message,
        ))
    });
    errors.dedup();
    errors
}
