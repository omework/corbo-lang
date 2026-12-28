//! Project-local navigation index. Only actual compiler bindings contribute
//! occurrences. Never find references by searching for matching text.
use super::{position::Lines, workspace::Documents, *};
use crate::{
    Program,
    ast::{NodeId, Visibility},
    symbol::{Symbol, SymbolId, SymbolKind as Kind},
    types::Type,
};
use std::collections::{BTreeMap, HashSet};

pub const TOKENS: [&str; 11] = [
    "namespace",
    "function",
    "method",
    "variable",
    "type",
    "struct",
    "enum",
    "enumMember",
    "property",
    "parameter",
    "typeParameter",
];
fn kind(k: Kind) -> (usize, u32) {
    match k {
        Kind::Module | Kind::Import => (0, 9),
        Kind::Function => (1, 3),
        Kind::Method | Kind::Constructor => (2, 2),
        Kind::Variable | Kind::Constant => (3, 6),
        Kind::Primitive(_) => (4, 7),
        Kind::Struct => (5, 22),
        Kind::Enum => (6, 13),
        Kind::Variant => (7, 20),
        Kind::Field => (8, 5),
        Kind::Parameter => (9, 6),
        Kind::TypeParameter => (10, 25),
    }
}

#[derive(Clone, Copy)]
struct Hit {
    span: Span,
    node: NodeId,
    id: SymbolId,
    definition: bool,
}
#[derive(Default)]
pub struct Index {
    names: BTreeMap<PathBuf, Vec<Hit>>,
    lines: BTreeMap<PathBuf, Lines>,
}
pub type Edits = BTreeMap<PathBuf, Vec<Value>>;

impl Index {
    pub fn build(loaded: &LoadedProgram) -> Self {
        let p = &loaded.program;
        let mut index = Self::default();
        for f in &loaded.sources.files {
            index.lines.insert(f.path.clone(), Lines::new(&f.text));
        }
        let mut hits = BTreeMap::new();
        let mut ambiguous = HashSet::new();
        let mut bind = |node, id, definition| {
            let Some(file) = loaded.sources.source(node) else {
                return;
            };
            let Some(component) = p.node(node) else {
                return;
            };
            let span = component.span();
            let Some(symbol) = p.symbols().symbol(id) else {
                return;
            };
            if span.end.saturating_sub(span.start) != symbol.name.chars().count()
                || span.end == span.start
            {
                return;
            }
            if let Some(name) = component.as_any().downcast_ref::<crate::ast::Identifier>()
                && name.text != symbol.name
            {
                return;
            }
            let key = (&file.path, span.start, span.end);
            if let Some(old) = hits.insert(
                key,
                Hit {
                    node,
                    id,
                    definition,
                    span,
                },
            ) {
                if old.id != id {
                    ambiguous.insert(key);
                } else if old.definition {
                    hits.insert(key, old);
                }
            }
        };
        for s in p.symbols().symbols() {
            if let Some(n) = p.symbols().name_node(s.id) {
                bind(n, s.id, true)
            }
        }
        for (n, id) in p.resolutions().iter() {
            if p.symbols().constructor_overloads(id).is_none() {
                bind(n, id, false)
            }
        }
        // The lexical target of `new` denotes a family. Bind only the
        // actual declaration selected by each concrete typing context.
        for value in p.callable_types().resolved().chain(
            p.body_types()
                .contexts()
                .flat_map(|b| b.callables.resolved()),
        ) {
            if let Some(id) = value.symbol
                && p.symbols().constructor_overloads(id).is_some()
                && let Some(name) = p
                    .node(value.node_id)
                    .and_then(|n| n.as_any().downcast_ref::<crate::ast::NameExpression>())
                && let Some(n) = name.path.segments.last().and_then(|s| s.name.node_id)
            {
                bind(n, id, false);
            }
        }
        for m in p
            .member_types()
            .resolved()
            .chain(p.body_types().contexts().flat_map(|b| b.members.resolved()))
        {
            bind(m.name, m.symbol, false);
        }
        for table in
            std::iter::once(p.value_types()).chain(p.body_types().contexts().map(|b| &b.values))
        {
            for (&n, &id) in &table.place_members {
                if let Some(field) = p
                    .node(n)
                    .and_then(|n| n.as_any().downcast_ref::<crate::ast::FieldProjection>())
                    && let Some(name) = field.name.node_id
                {
                    bind(name, id, false);
                }
            }
        }
        for (key, hit) in hits {
            if !ambiguous.contains(&key) {
                index.names.entry(key.0.clone()).or_default().push(hit);
            }
        }
        index
    }

    fn file(&self, path: &Path) -> &[Hit] {
        self.names.get(path).map_or(&[], Vec::as_slice)
    }
    fn hit(&self, path: &Path, i: usize) -> Option<Hit> {
        self.file(path)
            .iter()
            .copied()
            .find(|h| h.span.start <= i && i <= h.span.end)
    }
    fn describe(loaded: &LoadedProgram, s: &Symbol) -> String {
        let p = &loaded.program;
        if s.kind != Kind::Constructor
            && let Some(sig) = p.signature(s.id)
            && let Some(file) = loaded.sources.source(sig.header)
            && let Some(node) = p.node(sig.header)
        {
            let span = node.span();
            return file
                .text
                .chars()
                .skip(span.start)
                .take(span.end - span.start)
                .collect();
        }
        let ty = p.type_of_symbol(s.id).or_else(|| p.type_of(s.declaration));
        if let Some(ty) = ty {
            return format!(
                "{}: {}",
                s.name,
                crate::diagnostics::typing::type_name(p, ty)
            );
        }
        format!("{} {}", TOKENS[kind(s.kind).0], s.name)
    }
    pub fn tokens(&self, p: &Program, path: &Path) -> Value {
        let mut data = vec![];
        let (mut row, mut col) = (0, 0);
        for h in self.file(path) {
            let lines = &self.lines[path];
            let (r, c) = lines.at(h.span.start);
            let (end, last) = lines.at(h.span.end);
            if end != r || (row == r && c < col) {
                continue;
            }
            let k = p.symbols().symbol(h.id).unwrap().kind;
            data.extend([
                r - row,
                if row == r { c - col } else { c },
                last - c,
                kind(k).0,
                h.definition as usize,
            ]);
            row = r;
            col = c;
        }
        json!({"data":data})
    }
    pub fn complete(&self, loaded: &LoadedProgram, path: &Path, text: &str, i: usize) -> Value {
        let p = &loaded.program;
        let before = text.chars().take(i).collect::<String>();
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let prefix = before.trim_end_matches(word).trim_end();
        let member = prefix
            .strip_suffix('.')
            .or_else(|| prefix.strip_suffix("::"));
        let anchor = member.unwrap_or(prefix).trim_end();
        let at = anchor.chars().count();
        let Some(file) = loaded.sources.files.iter().find(|f| f.path == path) else {
            return json!([]);
        };
        // While typing a new receiver, only use the old lexical scope if
        // everything before that identifier still agrees with this revision.
        let prior = if member.is_some() {
            anchor.trim_end_matches(word)
        } else {
            anchor
        };
        if !file.text.starts_with(prior) {
            return json!([]);
        }
        let cursor = prior.chars().count();
        let nearest = p
            .node_scopes()
            .iter()
            .filter_map(|(&n, &scope)| {
                if loaded.sources.source(n)?.path != path {
                    return None;
                }
                let component = p.node(n)?;
                let span = component.span();
                let scope = if component.as_any().is::<crate::ast::Block>() {
                    p.introduced_scopes(n).first().copied().unwrap_or(scope)
                } else {
                    scope
                };
                (span.start <= cursor && cursor <= span.end).then_some((
                    span.end - span.start,
                    n,
                    scope,
                ))
            })
            .min();
        let receiver = if file.text.starts_with(anchor) {
            self.hit(path, at).map(|h| (h.id, h.node))
        } else {
            None
        }
        .or_else(|| {
            let (_, node, scope) = nearest?;
            let name = &anchor[prior.len()..];
            let id = p.symbols().lookup(scope, name)?;
            let symbol = p.symbols().symbol(id)?;
            if symbol.kind == Kind::Variable && p.node(symbol.declaration)?.span().end > cursor {
                return None;
            }
            Some((id, node))
        });
        let mut choices = BTreeMap::new();
        let mut add = |s: &Symbol| {
            choices.entry(s.name.clone()).or_insert_with(
                || json!({"label":s.name,"kind":kind(s.kind).1,"detail":Self::describe(loaded,s)}),
            );
        };
        if member.is_some() {
            if let Some((id, node)) = receiver
                && let Some(s) = p.symbols().symbol(id)
            {
                let ty = p
                    .type_of_symbol(id)
                    .or_else(|| p.expression_types().type_of(node));
                let owner = ty
                    .and_then(|t| p.types().get(t))
                    .and_then(|ty| match ty {
                        Type::Builtin(b) => p.symbols().primitive(*b),
                        Type::Partial { base, .. } => p.types().get(*base)?.symbol(),
                        ty => ty.symbol(),
                    })
                    .and_then(|id| p.symbols().symbol(id))
                    .unwrap_or(s);
                if let Some(scope) = owner.member_scope.and_then(|id| p.symbols().scope(id)) {
                    for &id in scope.symbols() {
                        let item = p.symbols().symbol(id).unwrap();
                        let instance = prefix.ends_with('.');
                        let associated = match item.kind {
                            Kind::Constructor | Kind::Variant => true,
                            Kind::Method => {
                                p.signature(id).is_some_and(|sig| sig.receiver.is_none())
                            }
                            _ => false,
                        };
                        if instance != associated
                            && (item.visibility == Visibility::Public
                                || Some(item.module) == p.module_of(node))
                        {
                            add(item);
                        }
                    }
                }
            }
        } else {
            let mut scope = nearest.map(|(_, _, scope)| scope).or_else(|| {
                self.file(path)
                    .iter()
                    .rev()
                    .find(|h| h.span.end <= i)
                    .and_then(|h| p.scope_of(h.node))
            });
            while let Some(current) = scope.and_then(|id| p.symbols().scope(id)) {
                for &id in current.symbols() {
                    let s = p.symbols().symbol(id).unwrap();
                    if s.kind != Kind::Variable
                        || p.node(s.declaration)
                            .is_some_and(|node| node.span().start < i)
                    {
                        add(s);
                    }
                }
                if current.is_module {
                    break;
                }
                scope = current.parent;
            }
        }
        json!(choices.into_values().collect::<Vec<_>>())
    }
    pub fn query(
        &self,
        draft: &Draft,
        docs: &Documents,
        path: &Path,
        at: usize,
        method: &str,
        params: &Value,
    ) -> Result<Value, &'static str> {
        let p = &draft.loaded.program;
        let Some(h) = self.hit(path, at) else {
            return Ok(Value::Null);
        };
        let s = p.symbols().symbol(h.id).unwrap();
        let range = self.lines[path].range(h.span);
        if method == "textDocument/hover" {
            return Ok(
                json!({"range":range,"contents":{"kind":"markdown","value":format!("```corbo\n{}\n```",Self::describe(&draft.loaded,s))}}),
            );
        }
        let references = self.names.iter().flat_map(|(file, hits)| {
            hits.iter()
                .filter(move |entry| entry.id == h.id)
                .map(move |entry| (file, entry))
        });
        if matches!(
            method,
            "textDocument/definition" | "textDocument/references"
        ) {
            let definition = method == "textDocument/definition";
            let mut locations=references.filter(|(_,entry)|if definition{entry.definition}else{!entry.definition||params["context"]["includeDeclaration"]==true})
                .map(|(file,entry)|json!({"uri":docs.uri(file),"range":self.lines[file].range(entry.span)}));
            return Ok(if definition {
                locations.next().unwrap_or(Value::Null)
            } else {
                Value::Array(locations.collect())
            });
        }
        let local = |file: &Path| {
            draft.target.root.as_ref().map_or_else(
                || draft.target.file.as_deref() == Some(file),
                |root| file.starts_with(root.join("src")),
            )
        };
        if matches!(
            s.kind,
            Kind::Module | Kind::Import | Kind::Constructor | Kind::Primitive(_)
        ) || matches!(s.name.as_str(), "self" | "main")
            || !references
                .clone()
                .any(|(file, entry)| entry.definition && local(file))
        {
            return Err("Only named project declarations can be renamed");
        }
        if method == "textDocument/prepareRename" {
            return Ok(json!({"range":range,"placeholder":s.name}));
        }
        let new = params["newName"].as_str().ok_or("Missing new name")?;
        if !package::identifier(new)
            || new.starts_with('_')
            || new.ends_with('_')
            || matches!(
                new,
                "new"
                    | "true"
                    | "false"
                    | "addrof"
                    | "valueof"
                    | "narrow"
                    | "return"
                    | "break"
                    | "continue"
                    | "self"
                    | "Self"
            )
        {
            return Err("Expected a valid Corbo identifier");
        }
        let mut edits = Edits::new();
        for (file, entry) in references {
            if !local(file) {
                return Err("Cannot rename across package boundaries");
            }
            let scope = p.scope_of(entry.node).unwrap_or(s.scope_id);
            if [scope, s.scope_id]
                .into_iter()
                .any(|scope| p.symbols().lookup(scope, new).is_some_and(|id| id != s.id))
            {
                return Err("The new name conflicts with a visible declaration");
            }
            edits
                .entry(file.clone())
                .or_default()
                .push(json!({"range":self.lines[file].range(entry.span),"newText":new}));
        }
        Ok(docs.edit(edits))
    }
}
