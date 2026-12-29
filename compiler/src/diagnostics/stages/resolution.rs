//! Source-level guidance from the failed resolver draft. Never install a
//! guessed binding. Keep a failed import and its dependent uses together.
use super::*;
use crate::{
    ast::ScopeId,
    resolver::{ResolutionError, ResolutionErrorKind as R},
    symbol::{ResolutionTable, Symbol, SymbolTable},
};
use std::collections::HashMap;

fn near(a: &str, b: &str) -> bool {
    if a.len() < 2 || a.len().abs_diff(b.len()) > 1 || !a.is_ascii() || !b.is_ascii() {
        return false;
    }
    let (a, b) = if a.len() > b.len() { (b, a) } else { (a, b) };
    let i = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    if a.len() < b.len() {
        return a[i..] == b[i + 1..];
    }
    i < a.len()
        && (a[i + 1..] == b[i + 1..]
            || i + 1 < a.len()
                && a[i + 2..] == b[i + 2..]
                && a.as_bytes()[i] == b.as_bytes()[i + 1]
                && a.as_bytes()[i + 1] == b.as_bytes()[i])
}

fn module_name(p: &Program, node: NodeId) -> Option<String> {
    let id = p.module_of(node)?;
    p.modules()
        .iter()
        .find(|m| m.id == id)
        .map(|m| m.path.join("::"))
}

fn public_path(
    p: &Program,
    symbols: &SymbolTable,
    usage: NodeId,
    symbol: &Symbol,
) -> Option<String> {
    if symbol.visibility != ast::Visibility::Public || !symbols.scope(symbol.scope_id)?.is_module {
        return None;
    }
    let from = p.module_packages.get(&p.module_of(usage)?)?;
    let to = p.module_packages.get(&symbol.module)?;
    if from != to
        && !p
            .package_dependencies
            .get(from)
            .is_some_and(|deps| deps.contains(to))
    {
        return None;
    }
    Some(format!(
        "{}::{}",
        module_name(p, symbol.declaration)?,
        symbol.name
    ))
}

impl Diagnostic {
    pub(crate) fn resolution_reports(
        map: &SourceMap,
        p: &Program,
        symbols: &SymbolTable,
        bindings: &ResolutionTable,
        scopes: &HashMap<NodeId, ScopeId>,
        errors: Vec<ResolutionError>,
        file: &Path,
    ) -> Vec<Self> {
        // Imports are resolved before bodies. Only group failures for the
        // actual leaf binding of a rejected import in the same module.
        let mut rejected = HashMap::new();
        let mut reports: Vec<Self> = vec![];
        for e in errors {
            let module = p.module_of(e.node_id);
            if let R::PrivateSymbol { name, .. } = &e.kind
                && let Some(path) = p
                    .parent(e.node_id)
                    .and_then(|id| p.node(id))
                    .and_then(|n| n.as_any().downcast_ref::<ast::ImportPath>())
                && path.group.is_none()
                && path.segments.last().and_then(|n| n.node_id()) == Some(e.node_id)
            {
                rejected.insert((module, name.clone()), reports.len());
            }
            if let R::UnknownName { name } = &e.kind
                && let Some(&index) = rejected.get(&(module, name.clone()))
            {
                reports[index].related(map, e.node_id, e.span, format!("`{name}` needed here"));
                continue;
            }
            if let R::UnresolvedImport { path } = &e.kind
                && let Some((package @ ("std" | "core"), _)) = path.split_once("::")
                && let Some((_, name)) = path.rsplit_once("::")
                && let Some(paths) = map.std_imports.get(name)
            {
                let mut d = Self::at(
                    map,
                    e.node_id,
                    e.span,
                    E0203,
                    format!("cannot resolve import `{path}`"),
                    file,
                );
                // A grouped leaf has a relative span. Replacing it with an
                // absolute path would duplicate the prefix or change siblings.
                let whole = d.text().as_deref() == Some(path.as_str());
                for candidate in paths {
                    if candidate == path || candidate.split("::").next() != Some(package) {
                        continue;
                    }
                    if whole {
                        d.edit(
                            Applicability::RequiresReview,
                            format!("Use `{candidate}` instead"),
                            candidate.clone(),
                        );
                    } else {
                        d.help(format!(
                            "Import `{name}` separately with `use {candidate};`"
                        ));
                    }
                }
                if !d.suggestions.is_empty() {
                    rejected.insert((module, name.to_owned()), reports.len());
                    reports.push(d);
                    continue;
                }
            }
            reports.push(Self::resolution(map, p, symbols, bindings, scopes, e, file));
        }
        ordered(reports)
    }

    fn import_suggestion(&mut self, path: &str) {
        let mut location = self.primary.location.clone();
        location.span = Span {
            line: 1,
            column: 1,
            start: 0,
            end: 0,
        };
        let newline = if location
            .source
            .as_deref()
            .is_some_and(|s| s.contains("\r\n"))
        {
            "\r\n"
        } else {
            "\n"
        };
        self.suggestions.push(Suggestion {
            message: format!("Import it with `use {path};`"),
            applicability: Applicability::RequiresReview,
            edits: vec![TextEdit {
                location,
                replacement: format!("use {path};{newline}"),
            }],
        });
    }

    fn resolution(
        map: &SourceMap,
        p: &Program,
        symbols: &SymbolTable,
        bindings: &ResolutionTable,
        scopes: &HashMap<NodeId, ScopeId>,
        e: crate::resolver::ResolutionError,
        file: &Path,
    ) -> Self {
        let code = match &e.kind {
            R::UnknownName { .. } => E0201,
            R::DuplicateDeclaration { .. } => E0202,
            R::UnresolvedImport { .. } | R::PackageNotDependency { .. } => E0203,
            R::PrivateSymbol { .. } | R::UseBeforeDeclaration { .. } => E0204,
            R::NativeOutsideUnchecked => E0503,
            _ => E0205,
        };
        let mut d = Self::at(
            map,
            e.node_id,
            e.span,
            code,
            typing::prose(&e.to_string(), "invalid name"),
            file,
        );

        match e.kind {
            R::UnsafeAddressOutsideStd => {
                d.help("Use `addrof(value)` in an unchecked block for scoped exclusive access.");
            }
            R::DuplicateDeclaration { previous, .. } => {
                d.associate(map, p, previous, "previous declaration here")
            }
            R::PrivateSymbol { name, declaration } => {
                if let Some(target) = bindings.get(declaration).and_then(|id| symbols.symbol(id))
                    && let Some(path) = public_path(p, symbols, e.node_id, target)
                    && let Some(module) = module_name(p, declaration)
                {
                    d.message = format!("`{module}` imports `{name}` privately");
                    d.associate(map, p, declaration, "private import here");
                    d.associate(
                        map,
                        p,
                        symbols.name_node(target.id).unwrap_or(target.declaration),
                        "public declaration here",
                    );
                    for id in &target.generic_parameters {
                        if let Some(parameter) = symbols.symbol(*id)
                            && let Some(bound) = parameter.type_restriction
                        {
                            d.associate(
                                map,
                                p,
                                bound,
                                &format!("allowed types for `{}`", parameter.name),
                            );
                        }
                    }
                    d.help(format!(
                        "Import the public declaration directly with `use {path};`"
                    ));
                } else {
                    d.associate(map, p, declaration, "declared here");
                }
            }
            R::UseBeforeDeclaration { declaration, .. } => {
                d.associate(map, p, declaration, "declared here")
            }
            R::UnresolvedImport { path } => {
                if path == "std" || path.starts_with("std::") {
                    d.help(
                        "Check the module name and the standard library selected by \
                         --stdlib-dir or CORBO_STDLIB_DIR.",
                    );
                }
            }
            R::UnknownName { name } => {
                let scope = ancestors(p, e.node_id).find_map(|n| scopes.get(&n).copied());
                // A visible type may contain a constant with the exact spelling.
                let mut owners = symbols.symbols().iter().filter_map(|ty| {
                    if ty.kind != SymbolKind::Struct
                        || symbols.lookup(scope?, &ty.name) != Some(ty.id)
                    {
                        return None;
                    }
                    let field = symbols.symbol(symbols.lookup_local(ty.member_scope?, &name)?)?;
                    (field.kind == SymbolKind::Constant
                        && (field.visibility == ast::Visibility::Public
                            || Some(field.module) == p.module_of(e.node_id)))
                    .then_some((ty, field))
                });
                if let Some((ty, field)) = owners.next()
                    && owners.next().is_none()
                    && d.text().as_deref() == Some(&name)
                {
                    let qualified = format!("{}::{name}", ty.name);
                    d.associate(
                        map,
                        p,
                        symbols.name_node(field.id).unwrap_or(field.declaration),
                        "associated constant declared here",
                    );
                    d.edit(
                        Applicability::RequiresReview,
                        format!("Qualify this constant as `{qualified}`"),
                        qualified,
                    );
                    return d;
                }
                if let Some(paths) = map.std_imports.get(&name) {
                    d.message = format!("`{name}` is not in scope");
                    for path in paths {
                        d.import_suggestion(path);
                    }
                    return d;
                }
                if let Some(owner) = crate::resolver::prelude_enum(&name)
                    && p.module_id("std").is_none()
                    && ancestors(p, e.node_id).any(|n| {
                        p.node(n)
                            .is_some_and(|x| x.as_any().is::<ast::NameExpression>())
                    })
                {
                    d.help(format!(
                        "`{name}` belongs to `std::{owner}`. Select the standard library \
                         with --stdlib-dir or CORBO_STDLIB_DIR."
                    ));
                    return d;
                }
                let mut scope = scope;
                while let Some(s) = scope.and_then(|id| symbols.scope(id)) {
                    let mut matches = s
                        .symbols()
                        .iter()
                        .filter_map(|&id| symbols.symbol(id))
                        .filter(|candidate| {
                            if !near(&name, &candidate.name) {
                                return false;
                            }
                            !matches!(candidate.kind, SymbolKind::Variable)
                                || p.node(candidate.declaration)
                                    .is_some_and(|n| n.span().end <= e.span.start)
                        });
                    if let Some(found) = matches.next() {
                        if matches.next().is_none() {
                            d.associate(
                                map,
                                p,
                                symbols.name_node(found.id).unwrap_or(found.declaration),
                                "similarly named declaration",
                            );
                            if d.text().as_deref() == Some(&name) {
                                d.edit(
                                    Applicability::RequiresReview,
                                    format!("Did you mean `{}`?", found.name),
                                    found.name.clone(),
                                );
                            }
                        }
                        break;
                    }
                    scope = s.parent
                }
            }
            _ => {}
        }
        if d.suggestions.is_empty() {
            d.help(d.code.explanation());
        }
        d
    }
}
