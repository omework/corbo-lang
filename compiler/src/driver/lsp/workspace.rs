use super::{
    index::{Edits, Index},
    position::Lines,
    *,
};
use crate::diagnostics::{Applicability, SourceLocation};
use std::collections::{BTreeMap, BTreeSet};

struct Document {
    uri: String,
    version: i64,
    root: PathBuf,
}
#[derive(Default)]
pub struct Documents {
    open: BTreeMap<PathBuf, Document>,
    cache: package::SourceCache,
    pub document_changes: bool,
}
impl Documents {
    pub fn uri(&self, path: &Path) -> String {
        self.open
            .get(path)
            .map_or_else(|| position::uri(path), |d| d.uri.clone())
    }
    fn version(&self, path: &Path) -> Option<i64> {
        self.open.get(path).map(|d| d.version)
    }
    pub fn edit(&self, edits: Edits) -> Value {
        if self.document_changes {
            let changes=edits.into_iter().map(|(path,edits)|json!({
                "textDocument":{"uri":self.uri(&path),"version":self.version(&path)},"edits":edits
            })).collect::<Vec<_>>();
            json!({"documentChanges":changes})
        } else {
            let changes = edits
                .into_iter()
                .map(|(path, e)| (self.uri(&path), e))
                .collect::<BTreeMap<_, _>>();
            json!({"changes":changes})
        }
    }

    fn diagnostic(&self, d: &Diagnostic) -> Value {
        let mut message = d.message.clone();
        if !d.primary.message.is_empty() {
            message.push_str(&format!("\n{}", d.primary.message));
        }
        for note in &d.notes {
            message.push_str(&format!("\nNote: {note}"));
        }
        for s in &d.suggestions {
            message.push_str(&format!("\nHelp: {}", s.message));
        }
        let related=d.secondary.iter().map(|label|json!({
            "location":{"uri":self.uri(&label.location.path),"range":range(&label.location)},
            "message":label.message
        })).collect::<Vec<_>>();
        json!({"range":range(d),"severity":d.severity as u8+1,"code":d.code.id(),"source":"corboc",
            "message":message,"relatedInformation":related,"data":{"stage":d.stage.name()}})
    }
    fn actions(&self, path: &Path, params: &Value, errors: &[Diagnostic]) -> Value {
        let mut actions = vec![];
        if let Some(kinds) = params["context"]["only"].as_array()
            && !kinds.iter().any(|k| k == "quickfix")
        {
            return json!([]);
        }
        let text = &self.cache.overlays[path];
        let bounds = &params["range"];
        let start = position::offset(text, &bounds["start"]).unwrap_or(0);
        let end = position::offset(text, &bounds["end"]).unwrap_or(usize::MAX);
        for d in errors
            .iter()
            .filter(|d| d.path == path && d.span.start <= end && d.span.end >= start)
        {
            for s in &d.suggestions {
                if s.edits.is_empty()
                    || s.edits.iter().any(|e| {
                        e.location.path != path || e.location.source.as_ref() != Some(text)
                    })
                {
                    continue;
                }
                let changes = s
                    .edits
                    .iter()
                    .map(|e| json!({"range":range(&e.location),"newText":e.replacement}))
                    .collect();
                actions.push(json!({"title":s.message,"kind":"quickfix","isPreferred":s.applicability==Applicability::Automatic,
                    "diagnostics":[self.diagnostic(d)],"edit":self.edit(BTreeMap::from([(path.to_owned(),changes)]))}));
            }
        }
        Value::Array(actions)
    }
}
fn range(at: &SourceLocation) -> Value {
    if let Some(text) = &at.source {
        return Lines::new(text).range(at.span);
    }
    let pos =
        json!({"line":at.span.line.saturating_sub(1),"character":at.span.column.saturating_sub(1)});
    json!({"start":pos,"end":pos})
}

// Successful syntax, resolution and typing are retained as the next pass's
// input. A failing pass ends this revision and cannot trigger later stages.
struct Project {
    due: Option<Instant>,
    phase: Option<Phase>,
    draft: Option<Draft>,
    index: Option<Index>,
    errors: Vec<Diagnostic>,
    dirty: bool,
    previous: Option<(LoadedProgram, Index)>,
}
impl Project {
    fn new() -> Self {
        Self {
            due: None,
            phase: None,
            draft: None,
            index: None,
            errors: vec![],
            dirty: true,
            previous: None,
        }
    }
    fn change(&mut self, save: bool) {
        if let (Some(draft), Some(index)) = (self.draft.take(), self.index.take()) {
            self.previous = Some((draft.loaded, index));
        }
        self.errors.clear();
        self.dirty = true;
        self.phase = None;
        self.due = Some(Instant::now() + Duration::from_millis(if save { 0 } else { 45 }));
    }
    fn step(
        &mut self,
        root: &Path,
        cache: &mut package::SourceCache,
        load: &LoadOptions,
        target: Option<Target>,
    ) {
        self.due = None;
        let result = if self.dirty {
            self.dirty = false;
            package::Target::resolve(root)
                .and_then(|input| {
                    let target = match target {
                        Some(t) => t,
                        None => native_target()?,
                    };
                    prepare(&input, load, None, Some(cache), target)
                })
                .map(|draft| {
                    self.draft = Some(draft);
                    self.phase = Some(Phase::Symbols);
                })
                .map_err(|e| vec![Diagnostic::from(e)])
        } else if let Some(phase) = self.phase.take() {
            let draft = self.draft.as_mut().unwrap();
            let result = draft.run(phase);
            if phase == Phase::Types {
                self.index = Some(Index::build(&draft.loaded));
                if result.is_ok() {
                    self.previous = None;
                }
            }
            if result.is_ok() {
                self.phase = match phase {
                    Phase::Symbols => Some(Phase::Types),
                    Phase::Types => Some(Phase::Ownership),
                    Phase::Ownership => None,
                };
            }
            result
        } else {
            return;
        };
        if let Err(errors) = result {
            self.errors = errors;
        }
        if let Some(phase) = self.phase {
            let delay = match phase {
                Phase::Symbols => 80,
                Phase::Types => 0,
                Phase::Ownership => 280,
            };
            self.due = Some(Instant::now() + Duration::from_millis(delay));
        }
    }
}

pub struct Workspace {
    docs: Documents,
    projects: BTreeMap<PathBuf, Project>,
    load: LoadOptions,
    target: Option<Target>,
    published: BTreeMap<String, Value>,
}
impl Workspace {
    pub fn new(load: LoadOptions, target: Option<Target>) -> Self {
        Self {
            docs: Documents::default(),
            projects: BTreeMap::new(),
            load,
            target,
            published: BTreeMap::new(),
        }
    }
    pub fn document_changes(&mut self, enabled: bool) {
        self.docs.document_changes = enabled
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.projects.values().filter_map(|p| p.due).min()
    }
    pub fn advance(&mut self) -> io::Result<()> {
        if let Some((root, p)) = self
            .projects
            .iter_mut()
            .filter(|(_, p)| p.due.is_some())
            .min_by_key(|(_, p)| p.due)
        {
            p.step(root, &mut self.docs.cache, &self.load, self.target);
        }
        self.publish()
    }
    fn publish(&mut self) -> io::Result<()> {
        let mut current = BTreeMap::<String, Value>::new();
        let docs = &self.docs;
        let mut add = |file: &Path, error: Option<&Diagnostic>| {
            let uri = docs.uri(file);
            let row = current.entry(uri.clone()).or_insert_with(|| {
                let mut row = json!({"uri":uri,"diagnostics":[]});
                if let Some(version) = docs.version(file) {
                    row["version"] = json!(version);
                }
                row
            });
            if let Some(e) = error {
                let errors = row["diagnostics"].as_array_mut().unwrap();
                let item = docs.diagnostic(e);
                if !errors.contains(&item) {
                    errors.push(item)
                }
            }
        };
        for (root, p) in &self.projects {
            if p.dirty {
                continue;
            }
            for (file, _) in docs.open.iter().filter(|(_, d)| &d.root == root) {
                add(file, None)
            }
            for d in &p.errors {
                add(&d.path, Some(d))
            }
        }
        for uri in self
            .published
            .keys()
            .chain(current.keys())
            .collect::<BTreeSet<_>>()
        {
            if self.published.get(uri) == current.get(uri) {
                continue;
            }
            let clear = json!({"uri":uri,"diagnostics":[]});
            let params = current.get(uri).unwrap_or(&clear);
            send(
                json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":params}),
            )?;
        }
        self.published = current;
        Ok(())
    }
    pub fn notify(&mut self, method: &str, params: &Value) -> io::Result<()> {
        if method == "workspace/didChangeWatchedFiles" {
            self.projects.clear();
            for (file, doc) in &mut self.docs.open {
                doc.root = package::Target::resolve(file)
                    .ok()
                    .and_then(|t| t.root)
                    .unwrap_or_else(|| file.clone());
                self.projects
                    .entry(doc.root.clone())
                    .or_insert_with(Project::new)
                    .change(false);
            }
            return Ok(());
        }
        let doc = &params["textDocument"];
        let Some(uri) = doc["uri"].as_str() else {
            return Ok(());
        };
        let Some(file) = position::path(uri).filter(|f| package::is_source(f)) else {
            return Ok(());
        };
        let docs = &mut self.docs;
        let root = if let Some(d) = docs.open.get(&file) {
            d.root.clone()
        } else {
            package::Target::resolve(&file)
                .ok()
                .and_then(|t| t.root)
                .unwrap_or_else(|| file.clone())
        };
        match method {
            "textDocument/didOpen" => {
                let (Some(text), Some(version)) = (doc["text"].as_str(), doc["version"].as_i64())
                else {
                    return Ok(());
                };
                docs.cache.overlays.insert(file.clone(), text.into());
                docs.open.insert(
                    file.clone(),
                    Document {
                        uri: uri.into(),
                        version,
                        root: root.clone(),
                    },
                );
            }
            "textDocument/didChange" => {
                let (Some(d), Some(v)) = (docs.open.get_mut(&file), doc["version"].as_i64()) else {
                    return Ok(());
                };
                if v <= d.version {
                    return Ok(());
                }
                let Some(text) =
                    position::change(&docs.cache.overlays[&file], &params["contentChanges"])
                else {
                    return Ok(());
                };
                docs.cache.overlays.insert(file.clone(), text.into());
                d.version = v;
            }
            "textDocument/didSave" if docs.open.contains_key(&file) => {
                if let Some(text) = params["text"].as_str() {
                    docs.cache.overlays.insert(file.clone(), text.into());
                }
            }
            "textDocument/didClose" => {
                docs.open.remove(&file);
                docs.cache.overlays.remove(&file);
                if !docs.open.values().any(|d| d.root == root) {
                    self.projects.remove(&root);
                }
                docs.cache.clear();
            }
            _ => return Ok(()),
        }
        if docs.open.contains_key(&file) {
            self.projects
                .entry(root.clone())
                .or_insert_with(Project::new);
        }
        for (key, p) in &mut self.projects {
            if key == &root
                || p.draft
                    .as_ref()
                    .is_some_and(|d| d.loaded.sources.files.iter().any(|f| f.path == file))
                || !p.errors.is_empty()
            {
                p.change(method == "textDocument/didSave");
            }
        }
        if method == "textDocument/didClose" {
            self.publish()?;
        }
        Ok(())
    }
    pub fn request(&mut self, method: &str, params: &Value) -> Result<Value, &'static str> {
        let file = params["textDocument"]["uri"]
            .as_str()
            .and_then(position::path)
            .ok_or("Expected a file URI")?;
        let root = &self
            .docs
            .open
            .get(&file)
            .ok_or("Document is not open")?
            .root;
        let p = self.projects.get_mut(root).unwrap();
        let actions = method == "textDocument/codeAction";
        while p.dirty
            || p.phase
                .is_some_and(|phase| phase != Phase::Ownership || actions)
        {
            p.step(root, &mut self.docs.cache, &self.load, self.target);
        }
        self.publish().map_err(|_| "Cannot write diagnostics")?;
        let root = &self.docs.open[&file].root;
        let p = &self.projects[root];
        if actions {
            return Ok(self.docs.actions(&file, params, &p.errors));
        }
        if method == "textDocument/semanticTokens/full" {
            return Ok(match (&p.draft, &p.index) {
                (Some(d), Some(index)) => index.tokens(&d.loaded.program, &file),
                _ => json!({"data":[]}),
            });
        }
        let text = &self.docs.cache.overlays[&file];
        let at = position::offset(text, &params["position"]).ok_or("Invalid UTF-16 position")?;
        if method == "textDocument/completion" {
            if let (Some(d), Some(index)) = (&p.draft, &p.index) {
                return Ok(index.complete(&d.loaded, &file, text, at));
            }
            if let Some((loaded, index)) = &p.previous {
                return Ok(index.complete(loaded, &file, text, at));
            }
            return Ok(json!([]));
        }
        if let (Some(d), Some(index)) = (&p.draft, &p.index) {
            if method.ends_with("ename") && !p.errors.is_empty() {
                return Err("Resolve errors before renaming");
            }
            return index.query(d, &self.docs, &file, at, method, params);
        }
        Ok(Value::Null)
    }
}
