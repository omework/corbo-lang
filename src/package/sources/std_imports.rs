//! Diagnostic candidates from the selected std tree. Discovery runs during
//! source loading, before symbol resolution. Only real active public AST items
//! can provide suggestions. Unused sources never become compilation inputs.
use super::*;

type Imports = BTreeMap<String, BTreeSet<String>>;

fn exports(
    items: &[ast::Item],
    module: &str,
    target: CompilationTarget,
    wanted: &HashSet<String>,
    out: &mut Imports,
) {
    for item in items {
        let (visibility, name) = match item {
            ast::Item::Struct(s) => (s.visibility, &s.name.text),
            ast::Item::Enum(e) => (e.visibility, &e.declaration.name.text),
            ast::Item::Function(f) => (f.header.visibility, &f.header.name.text),
            ast::Item::Constant(c) => (c.header.visibility, &c.header.name.text),
            ast::Item::Conditional(section) if target.matches(&section.condition.condition) => {
                exports(&section.items, module, target, wanted, out);
                continue;
            }
            _ => continue,
        };
        if visibility == ast::Visibility::Public && wanted.contains(name) {
            out.entry(name.clone())
                .or_default()
                .insert(format!("{module}::{name}"));
        }
    }
}

// Cheap rejection filter only. A word in a comment, string, native block or
// method cannot create a suggestion, because exports() verifies the AST.
fn may_declare(text: &str, wanted: &HashSet<String>) -> bool {
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        if word.rsplit([';', '}', ')', '{']).next() != Some("pub") {
            continue;
        }
        let mut rest = words.clone();
        let kind = match rest.next() {
            Some("async") => rest.next(),
            w => w,
        };
        if matches!(kind, Some("fn" | "const" | "enum" | "struct"))
            && let Some(next) = rest.next()
            && let Some(name) = next
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
            && wanted.contains(name)
        {
            return true;
        }
    }
    false
}

pub(super) fn discover(
    wanted: &HashSet<String>,
    modules: &BTreeMap<String, ModuleFiles>,
    loaded: &BTreeMap<String, Content>,
    target: CompilationTarget,
    parser: &cst::consumer::CompiledParser<'_>,
    mut cache: Option<&mut SourceCache>,
    include_core: bool,
) -> Imports {
    let mut out = Imports::new();
    for (module, files) in modules
        .iter()
        .filter(|(_, files)| files.owner == "std" || (include_core && files.owner == "core"))
    {
        if let Some(content) = loaded.get(module) {
            exports(&content.ast.items, module, target, wanted, &mut out);
            continue;
        }
        for path in &files.files {
            let Some(text) = cache
                .as_ref()
                .and_then(|c| c.overlays.get(path))
                .cloned()
                .or_else(|| std::fs::read_to_string(path).ok().map(Arc::<str>::from))
            else {
                continue;
            };
            if !may_declare(&text, wanted) {
                continue;
            }
            if let Some((_, ast)) = cache
                .as_ref()
                .and_then(|c| c.trees.get(path))
                .filter(|(t, _)| t == &text)
            {
                exports(&ast.items, module, target, wanted, &mut out);
                continue;
            }
            let Ok(tree) = parser.parse(&mut cst::consumer::Source::new(&text)) else {
                continue;
            };
            let Ok(ast) = ast::Builder::new().source_file(&tree) else {
                continue;
            };
            exports(&ast.items, module, target, wanted, &mut out);
            if let Some(c) = cache.as_deref_mut() {
                c.trees.insert(path.clone(), (text, ast));
            }
        }
    }
    out
}
