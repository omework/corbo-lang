//! Explicit filesystem/CLI orchestration; semantic stages never load predecessors.
mod cli;
pub(crate) mod dump;
mod lsp;
mod native;
pub mod profile;
pub mod watch;
pub use crate::diagnostics::Diagnostic;
use crate::diagnostics::ordered;
use crate::{
    package::{self, Graph, LoadOptions, LoadedProgram, PackageError},
    program::{Architecture, OperatingSystem, Target},
};
pub use cli::run;
use std::path::{Path, PathBuf};
pub fn native_target() -> Result<Target, PackageError> {
    let os = if cfg!(target_os = "macos") {
        OperatingSystem::Macos
    } else if cfg!(target_os = "linux") {
        OperatingSystem::Linux
    } else if cfg!(target_os = "windows") {
        OperatingSystem::Windows
    } else {
        return Err(PackageError::new("<target>", "unsupported host OS"));
    };
    let arch = if cfg!(target_arch = "aarch64") {
        Architecture::Aarch64
    } else if cfg!(target_arch = "x86_64") {
        Architecture::X86_64
    } else {
        return Err(PackageError::new(
            "<target>",
            "unsupported host architecture",
        ));
    };
    Ok(Target { os, arch })
}
#[derive(Debug)]
pub struct Checked {
    pub loaded: LoadedProgram,
    pub graph: Graph,
    pub target: package::Target,
}
/// Run a fresh compilation context through constant evaluation. No main or native
/// compiler is needed. Tracker remains useful after failures to support recovery.
pub fn check(
    input: &Path,
    options: &LoadOptions,
    tracker: &mut watch::Tracker,
) -> Result<Checked, Vec<Diagnostic>> {
    let target = package::Target::resolve(input).map_err(|e| vec![e.into()])?;
    check_target(&target, options, tracker)
}
pub fn check_target(
    target: &package::Target,
    options: &LoadOptions,
    tracker: &mut watch::Tracker,
) -> Result<Checked, Vec<Diagnostic>> {
    check_target_for(
        target,
        options,
        tracker,
        native_target().map_err(|e| vec![e.into()])?,
    )
}
/// Shared compilation pipeline entry for a resolved input and compilation target.
/// Called by CLI `once()` and the library check wrappers above. Runs package/source
/// loading (CST, AST and Program), symbols, types, ownership, memory planning and
/// constant evaluation in order. `emit()` continues with backend IR and C++;
/// `driver::native::build()` performs native compilation and linking for CLI builds.
pub fn check_target_for(
    target: &package::Target,
    options: &LoadOptions,
    tracker: &mut watch::Tracker,
    compilation: Target,
) -> Result<Checked, Vec<Diagnostic>> {
    let mut draft =
        prepare(target, options, Some(tracker), None, compilation).map_err(|e| vec![e.into()])?;
    for phase in [Phase::Symbols, Phase::Types, Phase::Ownership] {
        draft.run(phase)?;
    }
    Ok(Checked {
        loaded: draft.loaded,
        graph: draft.graph,
        target: draft.target,
    })
}

// Intermediate results remain private until every check succeeds. An editor
// can pause between stages, but only the full driver can publish a Checked program.
struct Draft {
    loaded: LoadedProgram,
    graph: Graph,
    target: package::Target,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Symbols,
    Types,
    Ownership,
}
fn prepare(
    target: &package::Target,
    options: &LoadOptions,
    mut tracker: Option<&mut watch::Tracker>,
    cache: Option<&mut package::SourceCache>,
    compilation: Target,
) -> Result<Draft, PackageError> {
    let target = target.clone();
    if let (Some(file), Some(tracker)) = (&target.file, tracker.as_deref_mut()) {
        tracker.file(file)?;
    }
    let graph = crate::timing::measure("package_graph", || {
        if let Some(root) = &target.root {
            Graph::load(root, options, &mut |path| {
                tracker.as_deref_mut().map_or(Ok(()), |t| t.root(path))
            })
        } else {
            Graph::standalone(options, &mut |path| {
                tracker.as_deref_mut().map_or(Ok(()), |t| t.root(path))
            })
        }
    })?;
    for package in graph.packages.values().filter(|p| !p.mutable) {
        if let Some(t) = tracker.as_deref_mut() {
            t.exclude(&package.root);
        }
    }
    let loaded = crate::timing::measure("source_loading", || {
        let modules = tracker
            .as_deref_mut()
            .and_then(|t| t.inputs.source_modules.as_mut());
        package::load_sources_with(&target, &graph, compilation, cache, modules)
    })?;
    crate::driver::dump::write("program", Some(&target.input), &loaded)
        .map_err(|e| PackageError::new(&target.input, format!("stage output: {e}")))?;
    Ok(Draft {
        target,
        graph,
        loaded,
    })
}

impl Draft {
    fn run(&mut self, phase: Phase) -> Result<(), Vec<Diagnostic>> {
        let Self { target, loaded, .. } = self;
        let persist = |result: std::io::Result<()>| {
            result.map_err(|e| {
                vec![Diagnostic::from(PackageError::new(
                    &target.input,
                    format!("stage output: {e}"),
                ))]
            })
        };

        let sources = &loaded.sources;
        let program = &mut loaded.program;
        let fallback = &target.input;

        match phase {
            Phase::Symbols => {
                crate::timing::measure("symbols", || {
                    crate::resolver::Resolver::new().resolve_reporting(
                        program,
                        |errors, p, symbols, scopes| {
                            ordered(
                                errors
                                    .into_iter()
                                    .map(|e| {
                                        Diagnostic::resolution(
                                            sources, p, symbols, scopes, e, fallback,
                                        )
                                    })
                                    .collect(),
                            )
                        },
                    )
                })?;
                persist(dump::write("symbols", None, &program.symbols_inspection()))?;
            }
            Phase::Types => {
                crate::timing::measure("types", || {
                    crate::type_analysis::TypeAnalyzer::new().resolve(program)
                })
                .map_err(|errors| {
                    ordered(
                        errors
                            .into_iter()
                            .map(|e| Diagnostic::typing(sources, program, e, fallback))
                            .collect(),
                    )
                })?;
                persist(dump::write("types", None, program.types_inspection()))?;
            }
            Phase::Ownership => {
                crate::timing::measure("ownership", || {
                    crate::ownership::OwnershipAnalyzer::new().resolve(program)
                })
                .map_err(|errors| {
                    ordered(
                        errors
                            .into_iter()
                            .map(|e| Diagnostic::ownership(sources, program, e, fallback))
                            .collect(),
                    )
                })?;
                persist(dump::write("ownership", None, program.ownership().unwrap()))?;

                crate::timing::measure("memory", || {
                    crate::memory::MemoryPlanner::new().plan(program)
                })
                .map_err(|errors| {
                    ordered(
                        errors
                            .into_iter()
                            .map(|e| Diagnostic::memory(sources, program, e, fallback))
                            .collect(),
                    )
                })?;
                persist(dump::write(
                    "memory",
                    None,
                    &program.memory().unwrap().inspection(),
                ))?;

                crate::timing::measure("constants", || {
                    crate::constant_eval::ConstantEvaluator::new().evaluate(program)
                })
                .map_err(|errors| {
                    ordered(
                        errors
                            .into_iter()
                            .map(|e| Diagnostic::constant(sources, program, e, fallback))
                            .collect(),
                    )
                })?;
                persist(dump::write(
                    "constants",
                    None,
                    &program.constants().unwrap().inspection(),
                ))?;
            }
        }
        Ok(())
    }
}
pub fn emit(checked: &mut Checked) -> Result<String, Vec<Diagnostic>> {
    let loaded = &mut checked.loaded;
    crate::timing::measure("backend_ir", || {
        crate::backend::Backend::new().lower(&mut loaded.program)
    })
    .map_err(|errors| {
        ordered(
            errors
                .into_iter()
                .map(|e| {
                    Diagnostic::backend(&loaded.sources, &loaded.program, e, &checked.target.input)
                })
                .collect(),
        )
    })?;
    dump::write(
        "backend_ir",
        None,
        &loaded.program.backend().unwrap().inspection(),
    )
    .map_err(|e| {
        vec![Diagnostic::from(PackageError::new(
            &checked.target.input,
            format!("stage output: {e}"),
        ))]
    })?;
    Ok(crate::timing::measure("cpp_emission", || {
        loaded.program.backend().unwrap().emit_cpp()
    }))
}
pub fn default_output(checked: &Checked) -> PathBuf {
    if let Some(root) = &checked.target.root {
        let manifest = &checked.graph.packages[&checked.graph.root_name].manifest;
        let name = manifest.binary.as_ref().unwrap_or(&manifest.name);
        root.join("build")
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    } else {
        let file = checked.target.file.as_ref().unwrap();
        file.parent().unwrap().join("build").join(format!(
            "{}{}",
            file.file_stem().unwrap().to_string_lossy(),
            std::env::consts::EXE_SUFFIX
        ))
    }
}
