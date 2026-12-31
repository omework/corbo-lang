use super::*;
use crate::diagnostics::{DiagnosticCode, SourceLocation};
use std::{
    ffi::OsString,
    io::{IsTerminal, Write},
    num::NonZeroUsize,
    time::{Duration, Instant},
};

const USAGE: &str = "usage: corboc new NAME\n       corboc lsp [--stdio] [--stdlib-dir DIR] [--target OS-ARCH]\n       corboc check [FILE|PACKAGE] [--watch] [--stdlib-dir DIR] [--target OS-ARCH] [--dump-stages DIR]\n       corboc build [FILE|PACKAGE] [--lib] [-o OUTPUT] [--stdlib-dir DIR] [--cxx COMPILER] [-j N | --jobs N] [--profile debug|release] [--cpu CPU] [--tune CPU] [--target OS-ARCH] [--dump-stages DIR]\n       corboc emit-cpp [FILE|PACKAGE] [-o OUTPUT] [--stdlib-dir DIR] [--target OS-ARCH] [--dump-stages DIR]\n       corboc explain CODE\n       Native build jobs default to available CPUs. Use --jobs 1 for serial builds.\n       Use --error-format json for structured diagnostics on stderr.";

#[derive(Debug)]
struct Options {
    command: String,
    input: PathBuf,
    output: Option<PathBuf>,
    dump_stages: Option<PathBuf>,
    watch: bool,
    library: bool,
    json: bool,
    target: Option<package::Target>,
    load: LoadOptions,
    cxx: Option<OsString>,
    jobs: Option<NonZeroUsize>,
    compilation: Option<Target>,
    optimization: profile::OptimizationOptions,
}

fn parse_jobs(value: &str) -> Result<NonZeroUsize, String> {
    value
        .parse::<NonZeroUsize>()
        .ok()
        .filter(|jobs| jobs.get() <= i32::MAX as usize)
        .ok_or_else(|| "--jobs requires a positive integer no greater than 2147483647".into())
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Options, String> {
    let command = args
        .next()
        .and_then(|s| s.into_string().ok())
        .ok_or(USAGE)?;
    if !matches!(command.as_str(), "new" | "check" | "build" | "emit-cpp") {
        return Err(USAGE.into());
    }
    let mut result = Options {
        command,
        input: PathBuf::from("."),
        output: None,
        dump_stages: None,
        watch: false,
        library: false,
        json: false,
        target: None,
        load: LoadOptions::default(),
        cxx: None,
        jobs: None,
        compilation: None,
        optimization: profile::OptimizationOptions::default(),
    };
    let mut input = false;
    let mut stdlib = false;
    let mut end_options = false;
    let mut build_profile = false;
    while let Some(arg) = args.next() {
        let text = arg.to_str().unwrap_or("");
        if !end_options && text == "--" {
            end_options = true;
            continue;
        }
        if !end_options && text.starts_with('-') {
            match text {
                "--dump-stages" if result.command != "new" && result.dump_stages.is_none() => {
                    result.dump_stages = Some(PathBuf::from(
                        args.next().ok_or("missing stage-output directory")?,
                    ));
                }
                "--error-format" if !result.json => {
                    if args.next().is_none_or(|a| a != "json") {
                        return Err("expected --error-format json".into());
                    }
                    result.json = true;
                }
                "--lib" if result.command == "build" && !result.library => result.library = true,
                "--watch" if result.command == "check" && !result.watch => result.watch = true,
                "-o" if matches!(result.command.as_str(), "build" | "emit-cpp")
                    && result.output.is_none() =>
                {
                    result.output = Some(PathBuf::from(args.next().ok_or("missing output path")?))
                }
                "--stdlib-dir" if result.command != "new" && !stdlib => {
                    result.load.stdlib =
                        Some(PathBuf::from(args.next().ok_or("missing STD directory")?));
                    stdlib = true;
                }
                "-j" | "--jobs" if result.command == "build" && result.jobs.is_none() => {
                    let jobs = args.next().ok_or("missing native job count")?;
                    result.jobs = Some(parse_jobs(jobs.to_str().unwrap_or(""))?);
                }
                flag if result.command == "build"
                    && result.jobs.is_none()
                    && (flag.starts_with("-j") || flag.starts_with("--jobs=")) =>
                {
                    result.jobs = Some(parse_jobs(
                        flag.strip_prefix("--jobs=").unwrap_or(&flag[2..]),
                    )?);
                }
                "--profile" if result.command == "build" && !build_profile => {
                    result.optimization.profile =
                        match args.next().and_then(|s| s.into_string().ok()).as_deref() {
                            Some("debug") => profile::BuildProfile::Debug,
                            Some("release") => profile::BuildProfile::Release,
                            _ => return Err("profile must be debug or release".into()),
                        };
                    build_profile = true;
                }
                "--cpu" if result.command == "build" && result.optimization.cpu.is_none() => {
                    result.optimization.cpu = Some(
                        args.next()
                            .and_then(|s| s.into_string().ok())
                            .ok_or("missing CPU name")?,
                    );
                }
                "--tune" if result.command == "build" && result.optimization.tune.is_none() => {
                    result.optimization.tune = Some(
                        args.next()
                            .and_then(|s| s.into_string().ok())
                            .ok_or("missing tuning name")?,
                    );
                }
                "--target" if result.command != "new" && result.compilation.is_none() => {
                    result.compilation = Some(profile::parse_target(
                        &args
                            .next()
                            .and_then(|s| s.into_string().ok())
                            .ok_or("missing target")?,
                    )?);
                }
                "--cxx" if result.command == "build" && result.cxx.is_none() => {
                    result.cxx = Some(args.next().ok_or("missing C++ compiler")?)
                }
                _ => return Err(format!("unsupported or duplicate option {text:?}\n{USAGE}")),
            }
        } else {
            if input {
                return Err(format!("unexpected extra target {:?}\n{USAGE}", arg));
            }
            result.input = PathBuf::from(arg);
            input = true;
        }
    }
    if result.command == "new" && !input {
        return Err("new requires one package name".into());
    }
    Ok(result)
}

fn clear_watch_screen(watch: bool, json: bool, terminal: bool, term: Option<&str>) -> bool {
    watch && !json && terminal && term != Some("dumb")
}

fn diagnostics(errors: Vec<Diagnostic>, json: bool) {
    if json {
        eprintln!(
            "{}",
            serde_json::Value::Array(errors.iter().map(Diagnostic::json).collect())
        );
        return;
    }
    let color = std::io::stderr().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && !std::env::var("TERM").is_ok_and(|v| v == "dumb");
    for error in errors {
        eprint!("{}", error.render(color));
    }
}

// Run one compilation attempt. Watch mode calls this again after a stable change.
fn once(options: &Options) -> (bool, watch::Tracker) {
    // Start each batch before even the earliest setup diagnostic. Leave
    // terminal scrollback intact and keep machine-readable streams clean.
    if clear_watch_screen(
        options.watch,
        options.json,
        std::io::stderr().is_terminal(),
        std::env::var("TERM").ok().as_deref(),
    ) {
        eprint!("\x1b[H\x1b[2J");
        let _ = std::io::stderr().flush();
    }
    let mut tracker = watch::Tracker::default();
    let start = Instant::now();
    let result = compile(options, &mut tracker);
    let elapsed = start.elapsed();
    let success = result.is_ok();
    match result {
        Ok(_) if options.json => diagnostics(vec![], true),
        Ok(status) => eprintln!("{status} ({})", duration_label(elapsed)),
        Err(errors) => {
            diagnostics(ordered(errors), options.json);
            if !options.json {
                eprintln!("{} failed ({})", options.command, duration_label(elapsed));
            }
        }
    }
    (success, tracker)
}

fn duration_label(elapsed: Duration) -> String {
    if elapsed < Duration::from_secs(1) {
        format!("{:.2} ms", elapsed.as_secs_f64() * 1000.0)
    } else {
        format!("{:.2} s", elapsed.as_secs_f64())
    }
}

// Return the success line only after all requested outputs are published.
fn compile(options: &Options, tracker: &mut watch::Tracker) -> Result<String, Vec<Diagnostic>> {
    let _timing = crate::timing::Span::new("compilation");
    let dump_error =
        |error| vec![PackageError::new(&options.input, format!("stage output: {error}")).into()];
    let dumps = options
        .dump_stages
        .as_deref()
        .map(dump::Session::start)
        .transpose()
        .map_err(dump_error)?;
    if let Some(session) = &dumps {
        tracker.exclude(session.root());
    }
    if options.watch && options.target.is_none() {
        // Observe an unresolved identity before trying it, including permission
        // failures, so recovery cannot be absorbed into a newer error baseline.
        if package::is_source(&options.input) {
            let _ = tracker.file(&options.input);
        } else {
            let _ = tracker.root(&options.input);
        }
    }
    if !options.json {
        eprintln!("Checking {}", options.input.display());
    }
    let checked = (|| {
        let target = options
            .target
            .clone()
            .map(Ok)
            .unwrap_or_else(|| package::Target::resolve(&options.input))
            .map_err(|e| vec![e.into()])?;
        let compilation = options
            .compilation
            .map(Ok)
            .unwrap_or_else(native_target)
            .map_err(|e| vec![e.into()])?;
        if options.watch && target.file.is_some() {
            tracker.inputs.source_modules = Some(Default::default());
        }
        // Start the shared compilation pipeline: packages, CST/AST/Program,
        // symbols, types, ownership, memory planning and constant evaluation.
        check_target_for(&target, &options.load, tracker, compilation)
    })();
    tracker.finish_selection();
    let result = (|| -> Result<String, Vec<Diagnostic>> {
        let mut checked = checked?;
        let scan_errors = tracker
            .before
            .errors()
            .map(Diagnostic::from)
            .collect::<Vec<_>>();
        if !scan_errors.is_empty() {
            return Err(scan_errors);
        }
        if options.command == "check" {
            return Ok(format!("Finished check: {}", options.input.display()));
        }
        // Continue the same pipeline with executable backend IR and C++ emission.
        let namespace = options.library.then(|| {
            if let Some(file) = &checked.target.file {
                file.file_stem().unwrap().to_string_lossy().into_owned()
            } else {
                checked.graph.root_name.clone()
            }
        });
        let cpp = emit_module(&mut checked, namespace.as_deref())?;
        let header = checked.loaded.program.backend().unwrap().library_header();
        dump::text("cpp", None, &cpp).map_err(|e| {
            vec![PackageError::new(&options.input, format!("stage output: {e}")).into()]
        })?;
        if options.command == "emit-cpp" {
            if let Some(path) = &options.output {
                native::write_atomic(path, &cpp).map_err(|e| vec![e.into()])?;
            } else {
                std::io::stdout()
                    .write_all(cpp.as_bytes())
                    .map_err(|e| vec![PackageError::io(Path::new("<stdout>"), e).into()])?;
            }
            Ok(match &options.output {
                Some(path) => format!("Emitted C++ to {}", path.display()),
                None => "Emitted C++ to stdout".into(),
            })
        } else {
            let output = options.output.clone().unwrap_or_else(|| {
                let output = default_output(&checked);
                if let Some(name) = &namespace {
                    output.with_file_name(format!("lib{name}.a"))
                } else {
                    output
                }
            });
            if options.output.is_none() {
                std::fs::create_dir_all(output.parent().unwrap())
                    .map_err(|e| vec![PackageError::io(&output, e).into()])?;
            }
            // Finish the build pipeline by compiling and linking the generated C++.
            crate::timing::measure("native", || {
                native::build(
                    &output,
                    &cpp,
                    namespace.as_deref().zip(header.as_deref()),
                    &checked.graph,
                    &options.load.cache,
                    options.cxx.as_deref(),
                    options.jobs,
                    &options.optimization,
                    checked.loaded.program.target().unwrap(),
                )
            })
            .map_err(|e| vec![Diagnostic::native(e)])?;
            dump::native(&output).map_err(|e| {
                vec![PackageError::new(&output, format!("stage output: {e}")).into()]
            })?;
            Ok(format!("Built {}", output.display()))
        }
    })();
    if let Some(session) = &dumps {
        session.finish(result.is_ok()).map_err(dump_error)?;
    }
    result
}

/// CLI status only. Library stages remain explicit and transactional.

pub fn run(args: impl IntoIterator<Item = OsString>) -> i32 {
    let args = args.into_iter().collect::<Vec<_>>();
    if args.len() == 1 && matches!(args[0].to_str(), Some("--help" | "-h")) {
        println!("{USAGE}");
        return 0;
    }

    if args.len() == 1 && args[0] == "--version" {
        println!("corboc {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }

    if args.first().is_some_and(|a| a == "lsp") {
        let mut options = args.into_iter().skip(1);
        let mut load = LoadOptions::default();
        let mut target = None;
        while let Some(flag) = options.next() {
            match flag.to_str() {
                Some("--stdio") => continue,
                Some("--stdlib-dir") => {
                    if let Some(dir) = options.next() {
                        load.stdlib = Some(dir.into());
                        continue;
                    }
                }
                Some("--target") => {
                    if let Some(t) = options.next().and_then(|v| v.into_string().ok())
                        && let Ok(parsed) = profile::parse_target(&t)
                    {
                        target = Some(parsed);
                        continue;
                    }
                }
                _ => {}
            }
            eprintln!("{USAGE}");
            return 2;
        }
        return lsp::run(load, target);
    }
    if args.first().is_some_and(|a| a == "explain") {
        if args.len() == 2
            && let Some(code) = args[1].to_str().and_then(DiagnosticCode::parse)
        {
            println!(
                "{} ({})\n\n{}",
                code.id(),
                code.stage().name(),
                code.explanation()
            );
            return 0;
        }
        eprintln!(
            "error[E0002]: expected a known diagnostic code, for example `corboc explain E0401`"
        );
        return 2;
    }
    let json = args
        .windows(2)
        .any(|w| w[0] == "--error-format" && w[1] == "json");
    let mut options = match parse(args.into_iter()) {
        Ok(o) => o,
        Err(e) => {
            diagnostics(
                vec![Diagnostic::new(
                    DiagnosticCode::E0002,
                    SourceLocation {
                        path: "<command>".into(),
                        source: None,
                        span: Default::default(),
                    },
                    e,
                )],
                json,
            );
            return 2;
        }
    };

    if options.command == "new" {
        let Some(name) = options.input.to_str() else {
            eprintln!("package name must be ASCII");
            return 2;
        };
        let cwd = match std::env::current_dir() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        };
        return match package::create(&cwd, name) {
            Ok(path) => {
                if options.json {
                    diagnostics(vec![], true)
                } else {
                    eprintln!("Created {}", path.display());
                }
                0
            }
            Err(e) => {
                diagnostics(vec![e.into()], options.json);
                1
            }
        };
    }

    options.target = package::Target::resolve(&options.input).ok();
    if !options.watch {
        return if once(&options).0 { 0 } else { 1 };
    }
    let (_, mut tracker) = once(&options);
    // A target resolution failure still watches its original identity.
    if tracker.inputs.roots.is_empty() && tracker.inputs.files.is_empty() {
        if package::is_source(&options.input) {
            let _ = tracker.file(&options.input);
        } else {
            let _ = tracker.root(&options.input);
        }
    }
    let mut debounce = watch::Debounce::new(tracker.before.clone());
    if !options.json {
        eprintln!(
            "Watching {} (250ms; Ctrl-C to stop)",
            options.input.display()
        );
    }
    loop {
        std::thread::sleep(Duration::from_millis(250));
        if debounce.update(tracker.inputs.snapshot()) {
            if options.target.is_none() {
                options.target = package::Target::resolve(&options.input).ok();
            }
            let (_, mut next) = once(&options);
            if next.inputs.roots.is_empty() && next.inputs.files.is_empty() {
                next = tracker;
                next.before = next.inputs.snapshot();
            }
            tracker = next;
            debounce = watch::Debounce::new(tracker.before.clone());
            if !options.json {
                eprintln!(
                    "Watching {} (250ms; Ctrl-C to stop)",
                    options.input.display()
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn options(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn duration_labels_use_milliseconds_for_short_attempts() {
        assert_eq!(duration_label(Duration::from_micros(1234)), "1.23 ms");
        assert_eq!(duration_label(Duration::from_secs(1)), "1.00 s");
        assert_eq!(duration_label(Duration::from_millis(2340)), "2.34 s");
    }

    #[test]
    fn native_job_limit_is_positive_unique_and_build_only() {
        assert!(options(&["build"]).unwrap().jobs.is_none());
        for args in [
            vec!["build", "-j", "3"],
            vec!["build", "--jobs", "3"],
            vec!["build", "-j3"],
            vec!["build", "--jobs=3"],
        ] {
            assert_eq!(options(&args).unwrap().jobs.unwrap().get(), 3);
        }
        for args in [
            vec!["build", "--jobs"],
            vec!["build", "-j", "0"],
            vec!["build", "--jobs", "-2"],
            vec!["build", "-jfoo"],
            vec!["build", "--jobs=2147483648"],
            vec!["build", "-j1", "--jobs", "2"],
            vec!["check", "-j2"],
            vec!["emit-cpp", "--jobs", "1"],
        ] {
            assert!(options(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn watch_clears_only_interactive_human_output() {
        for term in [Some("xterm-256color"), Some(""), None] {
            assert!(clear_watch_screen(true, false, true, term));
            assert!(!clear_watch_screen(false, false, true, term));
            assert!(!clear_watch_screen(true, true, true, term));
            assert!(!clear_watch_screen(true, false, false, term));
        }
        assert!(!clear_watch_screen(true, false, true, Some("dumb")));
    }

    #[test]
    fn build_profiles_and_targets_are_explicit_and_options_are_scoped() {
        let o = options(&[
            "build",
            "--profile",
            "debug",
            "--cpu",
            "native",
            "--tune",
            "generic",
            "--target",
            "macos-aarch64",
        ])
        .unwrap();
        assert_eq!(o.optimization.profile, profile::BuildProfile::Debug);
        assert_eq!(o.optimization.cpu.as_deref(), Some("native"));
        assert_eq!(
            o.compilation,
            Some(profile::parse_target("macos-aarch64").unwrap())
        );
        assert_eq!(
            options(&["build"]).unwrap().optimization.profile,
            profile::BuildProfile::Release
        );
        for args in [
            vec!["check", "--profile", "release"],
            vec!["emit-cpp", "--cpu", "native"],
            vec!["new", "p", "--target", "linux-x86_64"],
            vec!["build", "--profile", "fast"],
            vec!["build", "--cpu"],
            vec!["check", "--target", "wrong"],
            vec!["build", "--profile", "debug", "--profile", "release"],
        ] {
            assert!(options(&args).is_err(), "{args:?}");
        }
    }
}
