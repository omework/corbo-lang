use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "corbo package cli {} {}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, path: &str, text: &str) {
        let p = self.0.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_corboc"));
        command
            .current_dir(&self.0)
            .env_remove("CORBO_STDLIB_DIR")
            .env("CORBO_CACHE_DIR", self.0.join("cache"));
        command
    }
    fn run(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn success(o: Output) {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}
fn assert_timed_status(stderr: &str, prefix: &str) {
    let line = stderr.lines().last().expect("expected compiler status");
    let (status, elapsed) = line.rsplit_once(" (").expect(line);
    assert!(status.starts_with(prefix), "{line}");
    let value = elapsed
        .strip_suffix(" ms)")
        .or_else(|| elapsed.strip_suffix(" s)"))
        .expect(line);
    assert!(value.parse::<f64>().unwrap() >= 0.0, "{line}");
}

#[test]
fn compilation_status_reports_time_after_success_and_early_failure() {
    let t = Temp::new();
    t.write("main.crb", "fn main(){}");
    let checked = t.run(&["check", "main.crb"]);
    assert_timed_status(&String::from_utf8_lossy(&checked.stderr), "Finished check:");
    success(checked);
    let json = t.run(&["check", "main.crb", "--error-format", "json"]);
    assert_eq!(json.stderr, b"[]\n");
    success(json);
    t.write("file", "not a directory");
    let failed = t.run(&["check", "main.crb", "--dump-stages", "file/stages"]);
    assert!(!failed.status.success());
    assert_timed_status(&String::from_utf8_lossy(&failed.stderr), "check failed");
}

fn timing_stages(stderr: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(stderr);
    let mut pending = std::collections::BTreeMap::new();
    let mut stages = vec![];
    for line in text
        .lines()
        .filter(|line| line.starts_with("corboc-timing\t"))
    {
        let fields = line.split('\t').collect::<Vec<_>>();
        match fields[1] {
            "begin" => {
                assert_eq!(fields.len(), 6);
                let id = fields[2].parse::<u64>().unwrap();
                let parent = fields[3].parse::<u64>().unwrap();
                assert!(parent == 0 || pending.contains_key(&parent));
                assert!(pending.insert(id, fields[4].to_owned()).is_none());
                fields[5].parse::<u128>().unwrap();
            }
            "end" => {
                assert_eq!(fields.len(), 4);
                let id = fields[2].parse::<u64>().unwrap();
                fields[3].parse::<u128>().unwrap();
                stages.push(pending.remove(&id).expect("stage ended without beginning"));
            }
            _ => panic!("unknown timing record"),
        }
    }
    assert!(pending.is_empty(), "unfinished timing spans: {pending:?}");
    stages
}
fn inspection_runs(path: &std::path::Path) -> Vec<PathBuf> {
    let mut runs = std::fs::read_dir(path)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<Vec<_>>();
    runs.sort();
    runs
}
fn inspection_index(
    run: &std::path::Path,
) -> (String, std::collections::BTreeMap<String, PathBuf>) {
    let index = std::fs::read_to_string(run.join("index.tsv")).unwrap();
    let mut stages = std::collections::BTreeMap::new();
    for line in index.lines().filter(|l| !l.starts_with('#')) {
        let columns = line.split('\t').collect::<Vec<_>>();
        assert_eq!(columns.len(), 4);
        let file = run.join(columns[0]);
        assert_eq!(
            std::fs::metadata(&file).unwrap().len(),
            columns[3].parse::<u64>().unwrap()
        );
        stages.insert(columns[1].into(), file);
    }
    assert!(
        std::fs::read_dir(run).unwrap().all(|e| e
            .unwrap()
            .path()
            .extension()
            .is_none_or(|s| s != "tmp"))
    );
    (index, stages)
}
#[test]
fn stage_inspection_persists_actual_outputs_without_changing_cpp_or_publishing_failed_stages() {
    let t = Temp::new();
    t.write("main.crb", "fn main()i64{return 42;}");
    let plain = t.run(&["emit-cpp", "main.crb"]);
    assert!(plain.status.success());
    assert!(!t.0.join("dumps").exists());
    let saved = t.run(&["emit-cpp", "main.crb", "--dump-stages", "dumps"]);
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    assert_eq!(plain.stdout, saved.stdout);
    let runs = inspection_runs(&t.0.join("dumps"));
    assert_eq!(runs.len(), 1);
    let (index, stages) = inspection_index(&runs[0]);
    assert!(index.contains("# status\tcomplete"));
    for stage in [
        "grammar",
        "source",
        "cst",
        "ast",
        "program",
        "symbols",
        "types",
        "ownership",
        "memory",
        "constants",
        "backend_ir",
        "cpp",
    ] {
        assert!(stages.contains_key(stage), "missing {stage}");
    }
    assert_eq!(std::fs::read(&stages["cpp"]).unwrap(), plain.stdout);
    assert!(
        std::fs::read_to_string(&stages["ownership"])
            .unwrap()
            .contains("GuardedBodyProof")
    );
    assert!(
        std::fs::read_to_string(&stages["memory"])
            .unwrap()
            .contains("reservations")
    );
    assert!(!stages.contains_key("native"));
    t.write("bad.crb", "fn main()i64{return missing;}");
    assert!(
        !t.run(&["build", "bad.crb", "-o", "bad", "--dump-stages", "failed"])
            .status
            .success()
    );
    let runs = inspection_runs(&t.0.join("failed"));
    let (index, stages) = inspection_index(&runs[0]);
    assert!(index.contains("# status\tfailed"));
    assert!(stages.contains_key("program"));
    for stage in [
        "symbols",
        "types",
        "ownership",
        "memory",
        "constants",
        "backend_ir",
        "cpp",
        "native",
    ] {
        assert!(
            !stages.contains_key(stage),
            "failed stage published {stage}"
        );
    }
    assert!(!t.0.join("bad").exists());
    t.write("blocked", "not a directory");
    assert!(
        !t.run(&[
            "build",
            "main.crb",
            "-o",
            "blocked-output",
            "--dump-stages",
            "blocked"
        ])
        .status
        .success()
    );
    assert!(!t.0.join("blocked-output").exists());
}
#[test]
fn ownership_checks_each_body_once_before_the_single_memory_walk() {
    let t = Temp::new();
    for carry in [
        "fn carry(value:i64)i64 from value {return value;}",
        "fn carry(value:i64)i64{return value+1;}",
    ] {
        t.write(
            "main.crb",
            &format!("{carry}fn main()i64{{let n=41;return carry(n);}}"),
        );
        let checked = t
            .command()
            .env("CORBO_TIMINGS", "1")
            .args(["check", "main.crb"])
            .output()
            .unwrap();
        assert!(
            checked.status.success(),
            "{}",
            String::from_utf8_lossy(&checked.stderr)
        );
        let stages = timing_stages(&checked.stderr);
        let bodies: Vec<_> = stages
            .iter()
            .enumerate()
            .filter(|(_, name)| name.starts_with("ownership.mutations.body."))
            .collect();
        assert_eq!(bodies.len(), 2);
        assert_ne!(bodies[0].1, bodies[1].1);
        let index = |name| stages.iter().position(|v| v == name).unwrap();
        // timing_stages lists completed spans, so each body precedes its level.
        assert!(bodies[0].0 < index("ownership.mutations.level.0"));
        assert!(index("ownership.mutations.level.0") < bodies[1].0);
        assert!(bodies[1].0 < index("ownership.mutations.level.1"));
        assert!(index("ownership.mutations.level.1") < index("memory.flow"));
        assert_eq!(stages.iter().filter(|s| *s == "memory.flow").count(), 1);
        assert!(!stages.iter().any(|name| matches!(
            name.as_str(),
            "ownership.call_graph" | "memory.ownership_consumers" | "memory.project"
        )));
    }
}

#[test]
fn pipeline_timings_are_opt_in_and_preserve_emitted_cpp_and_failure_boundaries() {
    let t = Temp::new();
    t.write("main.crb", "fn main()i64{return 42;}");
    let plain = t
        .command()
        .env_remove("CORBO_TIMINGS")
        .args(["emit-cpp", "main.crb"])
        .output()
        .unwrap();
    assert!(plain.status.success());
    assert!(timing_stages(&plain.stderr).is_empty());
    assert_timed_status(
        &String::from_utf8_lossy(&plain.stderr),
        "Emitted C++ to stdout",
    );
    let details = |stderr: &[u8]| {
        String::from_utf8_lossy(stderr)
            .lines()
            .filter_map(|line| line.strip_prefix("corboc-address\t"))
            .map(|record| {
                let mut fields = record.split('\t');
                let phase = fields.next().unwrap().to_string();
                let calls = fields.next().unwrap().parse::<u64>().unwrap();
                let elapsed = fields.next().unwrap().parse::<u128>().unwrap();
                let own = fields.next().unwrap().parse::<u128>().unwrap();
                assert!(fields.next().is_none());
                assert!(own <= elapsed);
                (phase, (calls, elapsed, own))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    assert!(details(&plain.stderr).is_empty());
    let timed = t
        .command()
        .env_remove("CORBO_ADDRESS_TIMINGS")
        .env("CORBO_TIMINGS", "1")
        .args(["emit-cpp", "main.crb"])
        .output()
        .unwrap();
    assert!(
        timed.status.success(),
        "{}",
        String::from_utf8_lossy(&timed.stderr)
    );
    assert_eq!(plain.stdout, timed.stdout);
    let detailed = t
        .command()
        .env("CORBO_TIMINGS", "1")
        .env("CORBO_ADDRESS_TIMINGS", "1")
        .args(["emit-cpp", "main.crb"])
        .output()
        .unwrap();
    assert!(detailed.status.success());
    assert_eq!(plain.stdout, detailed.stdout);
    assert!(details(&timed.stderr).is_empty());
    let samples = details(&detailed.stderr);
    // No implicit scan of all slots or projections during address construction.
    assert_eq!(samples.len(), 4);
    for phase in ["Reservations", "Values", "Dependencies", "Bounds"] {
        assert!(samples[phase].0 > 0, "missing {phase}");
    }
    let stages = timing_stages(&timed.stderr);
    for name in [
        "compilation",
        "package_graph",
        "source_loading",
        "grammar",
        "cst",
        "ast",
        "program",
        "symbols",
        "types",
        "ownership",
        "memory",
        "constants",
        "backend_ir",
        "cpp_emission",
    ] {
        assert!(stages.iter().any(|stage| stage == name), "missing {name}");
    }
    assert!(!stages.iter().any(|name| name.starts_with("native")));
    t.write("bad.crb", "fn main()i64{return missing;}");
    let bad = t
        .command()
        .env("CORBO_TIMINGS", "1")
        .args(["build", "bad.crb", "-o", "bad"])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    assert_timed_status(&String::from_utf8_lossy(&bad.stderr), "build failed");
    let stages = timing_stages(&bad.stderr);
    assert!(stages.iter().any(|name| name == "symbols"));
    assert!(
        !stages
            .iter()
            .any(|name| name == "types" || name == "backend_ir" || name == "native")
    );
    assert!(!t.0.join("bad").exists());
}
#[test]
fn pipeline_timings_cover_native_units_and_linking_without_changing_execution() {
    if !cfg!(all(
        any(target_os = "macos", target_os = "linux"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    )) {
        return;
    }
    let t = Temp::new();
    t.write("main.crb", "fn main()i64{return 42;}");
    let built = t
        .command()
        .env("CORBO_TIMINGS", "1")
        // The reverted production worker setting no longer configures analysis.
        .env("CORBO_OWNERSHIP_WORKERS", "not-a-worker-count")
        .args(["build", "main.crb", "-o", "main", "--dump-stages", "dumps"])
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    assert_timed_status(&String::from_utf8_lossy(&built.stderr), "Built main");
    let stages = timing_stages(&built.stderr);
    for name in [
        "native",
        "native.setup",
        "native.program",
        "native.runtime.platform",
        "native.runtime.memory",
        "native.runtime.async",
        "native.link",
    ] {
        assert!(stages.iter().any(|stage| stage == name), "missing {name}");
    }
    assert_eq!(
        Command::new(t.0.join("main")).status().unwrap().code(),
        Some(42)
    );
    let runs = inspection_runs(&t.0.join("dumps"));
    let (index, outputs) = inspection_index(&runs[0]);
    assert!(index.contains("# status\tcomplete"));
    assert!(outputs.contains_key("native"));
    let ownership=std::fs::read_to_string(&outputs["ownership"]).unwrap();
    assert!(ownership.contains("LocalOwnershipEvidence"));
    assert!(ownership.contains("conditional_stack_graph"));

    assert_eq!(
        std::fs::read(&outputs["native"]).unwrap(),
        std::fs::read(t.0.join("main")).unwrap()
    );
    assert_eq!(
        Command::new(&outputs["native"]).status().unwrap().code(),
        Some(42)
    );
    for name in [
        "ownership.inputs",
        "ownership.shapes",
        "ownership.lowering",
        "ownership.mutations.level.0",
        "memory.flow",
        "memory.placement",
        "memory.linking",
        "memory.addresses",
        "dump.ownership",
    ] {
        assert!(stages.iter().any(|stage| stage == name), "missing {name}");
    }
    assert!(
        stages
            .iter()
            .all(|stage| !stage.starts_with("ownership.round."))
    );
    assert!(
        stages
            .iter()
            .any(|stage| stage.starts_with("ownership.mutations.body."))
    );
    assert!(!stages.iter().any(|stage| {
        stage.starts_with("ownership.parallel_body.")
            || stage.starts_with("ownership.dependency_frontier.")
    }));
}
#[test]
fn cli_and_generated_package_use_the_installed_binary_name() {
    let t = Temp::new();
    let version = t.run(&["--version"]);
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        concat!("corboc ", env!("CARGO_PKG_VERSION"))
    );

    let help = t.run(&["--help"]);
    assert!(help.status.success());
    let usage = String::from_utf8(help.stdout).unwrap();
    assert!(usage.starts_with("usage: corboc new NAME"));
    assert!(!usage.contains("corboc-rs"));

    success(t.run(&["new", "demo"]));
    let readme = std::fs::read_to_string(t.0.join("demo/README.md")).unwrap();
    for command in ["corboc check", "corboc check --watch", "corboc build"] {
        assert!(readme.lines().any(|line| line == command));
    }
}

#[test]
fn new_check_and_legacy_emission_work_without_a_native_toolchain() {
    let t = Temp::new();
    success(t.run(&["new", "demo"]));
    assert!(!t.0.join("demo/.git").exists());
    let saved = std::fs::read(t.0.join("demo/package.toml")).unwrap();
    assert!(!t.run(&["new", "demo"]).status.success());
    assert_eq!(std::fs::read(t.0.join("demo/package.toml")).unwrap(), saved);
    let checked = t
        .command()
        .env("PATH", "")
        .args(["check", "demo"])
        .output()
        .unwrap();
    success(checked);
    assert!(!t.0.join("demo/build").exists());
    success(t.run(&["emit-cpp", "demo/src/main.crb", "-o", "main.cpp"]));
    assert!(
        std::fs::read_to_string(t.0.join("main.cpp"))
            .unwrap()
            .contains("corbo_entry")
    );
    t.write("standalone.corbo", "fn library(){}");
    success(
        t.command()
            .env("PATH", "")
            .args(["check", "standalone.corbo"])
            .output()
            .unwrap(),
    );
    for args in [
        vec!["build", "--watch"],
        vec!["check", "-o", "bad"],
        vec!["check", "demo", "extra"],
        vec!["new", "../escape"],
        vec!["build", "-o"],
        vec!["check", "--watch", "--watch"],
    ] {
        assert!(!t.run(&args).status.success(), "{args:?}");
    }
}
#[test]
fn native_build_defaults_overrides_and_failure_publication() {
    if !cfg!(all(
        any(target_os = "macos", target_os = "linux"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    )) {
        return;
    }
    let t = Temp::new();
    success(t.run(&["new", "demo"]));
    t.write(
        "demo/package.toml",
        "[package]\nname='demo'\n[bin]\nname='chosen-name'\n",
    );
    t.write(
        "demo/src/main.crb",
        "use demo::math::value;fn main()i64{return value();}",
    );
    t.write("demo/src/math/a.crb", "pub fn value()i64{return 42;}");
    success(t.run(&["build", "demo"]));
    let binary = t.0.join("demo/build/chosen-name");
    assert_eq!(Command::new(&binary).status().unwrap().code(), Some(42));
    let saved = std::fs::read(&binary).unwrap();
    let failure = t
        .command()
        .env("CXX", "/not/a/compiler")
        .args(["build", "demo"])
        .output()
        .unwrap();
    assert!(!failure.status.success());
    assert_eq!(std::fs::read(&binary).unwrap(), saved);
    assert!(
        std::fs::read_dir(binary.parent().unwrap())
            .unwrap()
            .all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".corboc-"))
    );
    success(t.run(&["build", "demo", "-o", "explicit program"]));
    assert_eq!(
        Command::new(t.0.join("explicit program"))
            .status()
            .unwrap()
            .code(),
        Some(42)
    );
    t.write("single.corbo", "fn main()i64{return 7;}");
    success(t.run(&[
        "build",
        "single.corbo",
        "--profile",
        "debug",
        "--cpu",
        "native",
        "--tune",
        "native",
    ]));
    assert_eq!(
        Command::new(t.0.join("build/single"))
            .status()
            .unwrap()
            .code(),
        Some(7)
    );
    assert!(
        !t.run(&["build", "single.corbo", "-o", "missing/parent/program"])
            .status
            .success()
    );
}
struct Watch {
    child: Child,
    lines: mpsc::Receiver<String>,
}
impl Watch {
    fn start(t: &Temp, args: &[&str]) -> Self {
        let mut child = t
            .command()
            .args(args)
            .stderr(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let stderr = child.stderr.take().unwrap();
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }
    fn pass(&mut self) -> String {
        let end = Instant::now() + Duration::from_secs(30);
        let mut output = String::new();
        loop {
            let line = self
                .lines
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|e| panic!("watch timeout {e}: {output}"));
            output.push_str(&line);
            output.push('\n');
            if line.starts_with("Watching ") {
                assert!(!output.contains('\x1b'), "piped watch output: {output:?}");
                return output;
            }
        }
    }
    fn quiet(&self) {
        assert!(
            self.lines.recv_timeout(Duration::from_millis(850)).is_err(),
            "ignored input triggered a watch check"
        );
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[test]
fn standalone_watch_recovers_from_errors_atomic_saves_and_deletion() {
    let t = Temp::new();
    t.write("single.crb", "fn main(){missing;}");
    let mut w = Watch::start(&t, &["check", "--watch", "single.crb"]);
    let initial = w.pass();
    assert!(initial.contains("syntax"), "{initial}");
    assert_timed_status(initial.split_once("Watching ").unwrap().0, "check failed");
    t.write("single.crb", "fn main(){}");
    let fixed = w.pass();
    assert_timed_status(fixed.split_once("Watching ").unwrap().0, "Finished check:");
    t.write("unrelated.crb", "bad syntax");
    w.quiet();
    t.write("replacement.tmp", "fn main()i64{return unknown;}");
    std::fs::rename(t.0.join("replacement.tmp"), t.0.join("single.crb")).unwrap();
    let error = w.pass();
    assert!(error.contains("unknown name"), "{error}");
    std::fs::remove_file(t.0.join("single.crb")).unwrap();
    assert!(w.pass().contains("selected source file is missing"));
    t.write("single.crb", "fn main(){}");
    assert!(w.pass().contains("Finished check"));
    assert!(!t.0.join("build").exists());
}
#[test]
fn file_watch_ignores_broken_siblings_but_rechecks_selected_and_imported_sources() {
    let t = Temp::new();
    t.write("package.toml", "[package]\nname='app'");
    let selected = "use app::math::value;fn test()i64{return value();}";
    t.write("src/entry.crb", selected);
    t.write("src/broken.crb", "invalid sibling");
    t.write("src/math/value.crb", "pub fn value()i64{return 1;}");
    let mut w = Watch::start(&t, &["check", "--watch", "src/entry.crb"]);
    let pass = w.pass();
    assert!(pass.contains("Finished check"), "{pass}");
    t.write("src/broken.crb", "still broken");
    t.write("src/another.corbo", "another invalid sibling");
    t.write("src/unrelated/module.crb", "invalid module");
    w.quiet();
    t.write("src/entry.crb", "struct Point{x:i64;new(){}}");
    let pass = w.pass();
    assert!(
        pass.contains("E0414") && pass.contains("entry.crb") && !pass.contains("broken.crb"),
        "{pass}"
    );
    t.write("src/entry.crb", selected);
    assert!(w.pass().contains("Finished check"));
    t.write("src/math/other.crb", "invalid imported companion");
    assert!(w.pass().contains("math/other.crb"));
    t.write("src/math/other.crb", "fn other(){}");
    assert!(w.pass().contains("Finished check"));
    t.write("src/entry.crb", &selected.replace("math", "missing"));
    assert!(!w.pass().contains("Finished check"));
    t.write("src/missing/a.crb", "pub fn value()i64{return 2;}");
    assert!(w.pass().contains("Finished check"));
    t.write("src/math/other.crb", "no longer imported");
    w.quiet();
    drop(w);
    let mut package = Watch::start(&t, &["check", "--watch", "."]);
    assert!(package.pass().contains("another.corbo"));
}

#[test]
fn package_file_watch_refreshes_dependencies_and_preserves_manifest_context() {
    let t = Temp::new();
    t.write(
        "app/package.toml",
        "[package]\nname='app'\n[dependencies]\nlib={path='../a'}",
    );
    t.write("app/src/main.crb", "broken unrelated main");
    t.write(
        "app/src/selected/a.crb",
        "use lib::value;fn selected()i64{return value();}",
    );
    for folder in ["a", "b"] {
        t.write(&format!("{folder}/package.toml"), "[package]\nname='lib'");
        t.write(
            &format!("{folder}/src/a.crb"),
            "pub fn value()i64{return 1;}",
        );
    }
    t.write(
        "a/package.toml",
        "[package]\nname='lib'\n[dependencies]\nleaf={path='../leaf'}",
    );
    t.write(
        "a/src/a.crb",
        "use leaf::answer;pub fn value()i64{return answer();}",
    );
    t.write("leaf/package.toml", "[package]\nname='leaf'");
    t.write("leaf/src/a.crb", "pub fn answer()i64{return 1;}");
    let mut w = Watch::start(&t, &["check", "app/src/selected/a.crb", "--watch"]);
    assert!(w.pass().contains("Finished check"));
    t.write("leaf/src/a.crb", "pub fn answer()i64{return missing;}");
    assert!(w.pass().contains("leaf/src/a.crb"));
    t.write("leaf/src/a.crb", "pub fn answer()i64{return 2;}");
    assert!(w.pass().contains("Finished check"));
    t.write("a/src/a.crb", "pub fn value()i64{return unknown;}");
    let error = w.pass();
    assert!(
        error.contains("a/src/a.crb") && error.contains("unknown name"),
        "{error}"
    );
    t.write(
        "app/package.toml",
        "[package]\nname='app'\n[dependencies]\nlib={path='../b'}",
    );
    assert!(w.pass().contains("Finished check"));
    t.write("b/src/a.crb", "pub fn value()i64{return missing;}");
    assert!(w.pass().contains("b/src/a.crb"));
    t.write("b/src/a.crb", "pub fn value()i64{return 2;}");
    assert!(w.pass().contains("Finished check"));
    t.write("leaf/src/a.crb", "pub fn answer()i64{return unknown;}");
    w.quiet();
    for folder in ["app/build", "app/target", "app/.hidden", "app/node_modules"] {
        t.write(&format!("{folder}/bad.crb"), "bad");
    }
    w.quiet();
    std::fs::remove_file(t.0.join("app/package.toml")).unwrap();
    let error = w.pass();
    assert!(
        error.contains("package.toml") && !error.contains("Finished check"),
        "{error}"
    );
    t.write(
        "app/package.toml",
        "[package]\nname='app'\n[dependencies]\nlib={path='../b'}",
    );
    assert!(w.pass().contains("Finished check"));
}
#[test]
fn pinned_git_dependencies_are_cached_by_commit_and_checked_for_mutations() {
    let t = Temp::new();
    t.write("repo/package.toml", "[package]\nname='lib'");
    t.write("repo/src/a.crb", "pub fn value()i64{return 4;}");
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .current_dir(t.0.join("repo"))
            .args(args)
            .env("GIT_AUTHOR_NAME", "Jabar")
            .env("GIT_COMMITTER_NAME", "Jabar")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_owned()
    };
    git(&["init", "--quiet"]);
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "fixture"]);
    let rev = git(&["rev-parse", "HEAD"]);
    t.write(
        "app/package.toml",
        &format!("[package]\nname='app'\n[dependencies]\nlib={{git='../repo',rev='{rev}'}}"),
    );
    t.write(
        "app/src/main.crb",
        "use lib::value;fn main()i64{return value();}",
    );
    success(t.run(&["check", "app"]));
    std::fs::remove_dir_all(t.0.join("repo")).unwrap();
    success(t.run(&["check", "app"]));
    let cached = std::fs::read_dir(t.0.join("cache"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.join("src/a.crb").exists())
        .unwrap();
    std::fs::write(cached.join("src/a.crb"), "tampered").unwrap();
    let error = t.run(&["check", "app"]);
    assert!(!error.status.success());
    assert!(String::from_utf8_lossy(&error.stderr).contains("local modifications"));
}

#[cfg(unix)]
#[test]
fn installed_compiler_discovers_std_through_an_executable_alias() {
    let t = Temp::new();
    let installed = t.0.join("install/bin/corboc");
    std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_corboc"), &installed).unwrap();
    t.write(
        "install/share/corbo/stdlib/src/a.crb",
        "pub fn answer()i64{return 42;}",
    );
    t.write(
        "library.crb",
        "use std::answer;fn library()i64{return answer();}",
    );
    let alias = t.0.join("compiler-alias");
    std::os::unix::fs::symlink(&installed, &alias).unwrap();
    let output = Command::new(alias)
        .current_dir(&t.0)
        .env_remove("CORBO_STDLIB_DIR")
        .args(["check", "library.crb"])
        .output()
        .unwrap();
    success(output);
    assert!(!t.0.join("build").exists());
}

#[test]
fn closure_source_passes_the_shared_pipeline_and_runs_as_native_binary() {
    let t = Temp::new();
    t.write(
        "closure.corbo",
        "fn main()i64{let n=7;let f=|x:i64|{n+x};return f(3);}",
    );
    success(t.run(&["check", "closure.corbo"]));
    success(t.run(&["build", "closure.corbo", "-o", "closure"]));
    assert_eq!(
        Command::new(t.0.join("closure")).status().unwrap().code(),
        Some(10)
    );
}

#[test]
fn generic_alias_specializations_pass_the_shared_pipeline_and_run() {
    let t = Temp::new();
    t.write("generic.corbo", "#(type:T)fn identity(value:T)T from value {return value;}fn main()i64{let f=identity;let a=f(4);let b=f<u8>(3);if b==3{a+=1;}return a;}");
    success(t.run(&["check", "generic.corbo"]));
    success(t.run(&["build", "generic.corbo", "-o", "generic"]));
    assert_eq!(
        Command::new(t.0.join("generic")).status().unwrap().code(),
        Some(5)
    );
}

#[test]
fn migrated_std_modules_use_the_shared_source_to_binary_pipeline() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write(
        "stdlib.crb",
        r#"
use std::num::min_i64;
use std::time::Duration;
use std::text::{SliceError, Utf8Error};
fn main() i64 {
    let left = 7;
    let right = 3;
    let small = min_i64(left, right);
    if small != 3 || left != 7 || right != 3 { return 1; }
    let seconds = Duration::from_secs(2);
    if seconds.as_nanos() != 2000000000 { return 2; }
    let millis = Duration::from_millis(3);
    if millis.as_nanos() != 3000000 { return 3; }
    let nanos = Duration::from_nanos(5);
    if nanos.as_nanos() != 5 { return 4; }
    let result = 0;
    let error = SliceError::OutOfBounds;
    match error {
        SliceError::OutOfBounds => { result += 20; },
        SliceError::NotCharBoundary => { return 5; }
    }
    let other = SliceError::NotCharBoundary;
    match other {
        SliceError::NotCharBoundary => { result += 10; },
        _ => { return 6; }
    }
    let utf8 = Utf8Error::InvalidEncoding;
    match utf8 { Utf8Error::InvalidEncoding => { result += 12; } }
    return result;
}
"#,
    );
    for args in [
        vec!["check", "stdlib.crb"],
        vec!["build", "stdlib.crb", "-o", "stdlib"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("stdlib")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn migrated_std_duration_preserves_checked_overflow() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write("overflow.crb", "use std::time::Duration;fn main()i64{let value=Duration::from_secs(18446744073709551615);return 0;}");
    success(
        t.command()
            .env("CORBO_STDLIB_DIR", &stdlib)
            .args(["build", "overflow.crb", "-o", "overflow"])
            .output()
            .unwrap(),
    );
    let output = Command::new(t.0.join("overflow")).output().unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("overflow"),
        "{output:?}"
    );
}

#[test]
fn migrated_std_native_time_uses_constant_pointer_bindings_and_ordinary_results() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write("clock.crb", "use std::{Result,Option};use std::sys::time::{clock,pause};use std::time::{Duration,Instant};fn main()i64{let (status,before)=clock();if status!=0{return 1;}let delay:u64=1;if pause(delay)!=0{return 2;}let (after_status,after)=clock();if after_status!=0||after<before{return 3;}if let value=Option::Some(42){if value!=42{return 4;}}else{return 5;}if let instant=Instant::now(){let delta=Duration::from_nanos(0);let deadline=instant.after(delta);if let remaining=deadline.remaining(){if remaining.as_nanos()!=0{return 6;}}else{return 7;}if let elapsed=instant.elapsed(){return 42;}else{return 8;}}return 9;}");
    for args in [
        vec!["check", "clock.crb"],
        vec!["build", "clock.crb", "-o", "clock"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("clock")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn migrated_std_io_options_preserve_public_flags_metadata_and_variants() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write("options.crb","use std::io::{FileStats,FileMode,FilePerm,SeekFrom};fn main()i64{let info=FileStats::new(123);if info.size()!=123{return 1;}if FileMode::CREATE_NEW!=(FileMode::CREATE|FileMode::EXCLUSIVE){return 2;}if FileMode::READ_WRITE!=FileMode::read_write(){return 3;}let permission=FilePerm::Perm(420);let offset=SeekFrom::Current(-7);let result=0;match permission{FilePerm::Perm(bits)=>{if bits==420{result+=35;}else{return 4;}},FilePerm::DefaultMode=>{return 5;}}match offset{SeekFrom::Current(delta)=>{result-=delta;},_=>{return 6;}}return result;}");
    success(
        t.command()
            .env("CORBO_STDLIB_DIR", &stdlib)
            .args(["build", "options.crb", "-o", "options"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        Command::new(t.0.join("options")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn std_prelude_variants_execute_with_their_generic_owners_and_nested_payloads() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write("package.toml", "[package]\nname='app'");
    t.write(
        "src/main.crb",
        r#"
use std::{Option,Result};
fn maybe(b:bool) Option<i64> {
    if b {return Some(42);}
    return None;
}
fn get(b:bool) Result<Option<i64>,i64> {
    if b {return Ok(maybe(b));}
    return Err(5);
}
fn main()i64 {
    match maybe(false) { Some(x)=>{return 1;},None=>{} }
    match get(false) { Ok(x)=>{return 2;},Err(n)=>{if n!=5{return 3;}} }
    match get(true) { Ok(Some(x))=>{return x;},_=>{return 4;} }
}
"#,
    );
    success(
        t.command()
            .env("CORBO_STDLIB_DIR", &stdlib)
            .args(["build", ".", "-o", "variants"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        Command::new(t.0.join("variants")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn migrated_std_result_and_option_use_generic_variants_and_shared_propagation() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write(
        "results.crb",
        r#"
use std::{Result, Option};
enum Code { Missing }
fn step(found:read bool) Result<i64,Code> {
    if found { return Result::Ok(21); }
    return Result::Err(Code::Missing);
}
fn propagate(found:read bool) Result<i64,Code> {
    let value=step(found)?;
    return Result::Ok(value*2);
}
fn optional(found:read bool) Option<i64> {
    if found { return Option::Some(42); }
    return Option::None;
}
fn main() i64 {
    let yes=true;
    let no=false;
    if let value=propagate(yes) { if value!=42 { return 1; } } else { return 2; }
    let failure=propagate(no);
    match failure {
        Result::Err(code)=>{match code { Code::Missing=>{} }},
        _=>{return 3;}
    }
    if let value=optional(no) { return 4; }
    if let value=optional(yes) { return value; }
    return 5;
}
"#,
    );
    for args in [
        vec!["check", "results.crb"],
        vec!["build", "results.crb", "-o", "results"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("results")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn migrated_std_timer_wait_and_sleep_use_shared_planned_storage() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write("timer.crb", "use std::time::{Duration,Instant,Timer,sleep};fn main()i64{let zero=Duration::from_nanos(0);if let timer=Timer::after(zero){if let done=timer.wait(){}else{return 1;}if let done=timer.wait(){}else{return 2;}}else{return 3;}if let instant=Instant::now(){let timer=Timer::at(instant);if let done=timer.wait(){}else{return 6;}}else{return 7;}if let done=sleep(zero){}else{return 4;}let short=Duration::from_millis(2);if let done=sleep(short){return 42;}return 5;}");
    for args in [
        vec!["check", "timer.crb"],
        vec!["build", "timer.crb", "-o", "timer"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("timer")).status().unwrap().code(),
        Some(42)
    );
}

fn copy_std_sources(source: &std::path::Path, dest: &std::path::Path) {
    std::fs::create_dir_all(dest).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            copy_std_sources(&path, &dest.join(entry.file_name()));
        } else if path.extension().is_some_and(|s| s == "crb") {
            std::fs::copy(&path, dest.join(entry.file_name())).unwrap();
        }
    }
}

#[test]
fn migrated_std_timer_propagates_clock_failure_and_restores_its_receiver() {
    let t = Temp::new();
    let stdlib = t.0.join("stdlib");
    copy_std_sources(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src"),
        &stdlib,
    );
    // The real Timer/Instant sources are unchanged. This ordinary test clock
    // succeeds at construction and fails inside wait; it uses the same pipeline.
    std::fs::write(
        stdlib.join("sys/time/time.crb"),
        r#"
        pub fn clock()(i64,u64){
            let status:i64=0;let ticks:u64=0;
            unchecked{let output=addrof(status);@c++(includes={"stdint.h"}){
                static int calls=0;
                if(calls++!=0){*static_cast<int64_t*>(${output})=-1;}
            }}
            return(status,ticks);
        }
        pub fn pause(nanos:read u64)i64{return 0;}
    "#,
    )
    .unwrap();
    t.write("failed_timer.crb", "use std::{Result};use std::time::{Timer,Duration,Error};fn main()i64{let zero=Duration::from_nanos(0);if let timer=Timer::after(zero){let first=timer.wait();match first{Result::Err(error)=>{match error{Error::ClockFailure=>{},_=>{return 1;}}},_=>{return 2;}}let second=timer.wait();match second{Result::Err(error)=>{match error{Error::ClockFailure=>{return 42;},_=>{return 3;}}},_=>{return 4;}}}return 5;}");
    for args in [
        vec!["check", "failed_timer.crb"],
        vec!["build", "failed_timer.crb", "-o", "failed_timer"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("failed_timer"))
            .status()
            .unwrap()
            .code(),
        Some(42)
    );
}

#[test]
fn migrated_std_ipv4_preserves_octet_order_ports_and_input_restitution() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write(
        "ipv4.crb",
        r#"
use std::net::ipv4::{Addr,SocketAddr,from_parts};
fn main() i64 {
    let a:u8=192;
    let b:u8=168;
    let c:u8=1;
    let d:u8=7;
    let port:u16=65535;
    let ip=Addr::new(a,b,c,d);
    let endpoint=SocketAddr::new(ip,port);
    if endpoint.ipv4_bits()!=3232235783 || endpoint.port()!=65535 { return 1; }
    if a!=192 || b!=168 || c!=1 || d!=7 || port!=65535 { return 2; }
    let again=SocketAddr::new(ip,port);
    if again.ipv4_bits()!=3232235783 { return 3; }
    let all=from_parts(4294967295,65535);
    if all.ipv4_bits()!=4294967295 || all.port()!=65535 { return 4; }
    let zero=from_parts(0,0);
    if zero.ipv4_bits()!=0 || zero.port()!=0 { return 5; }
    let order=from_parts(16909060,80);
    if order.ipv4_bits()!=16909060 || order.port()!=80 { return 6; }
    return 42;
}
"#,
    );
    for args in [
        vec!["check", "ipv4.crb"],
        vec!["build", "ipv4.crb", "-o", "ipv4"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("ipv4")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn migrated_std_datagrams_and_socket_errors_use_ordinary_storage_and_variants() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write("datagram.crb", r#"
use std::net::{datagram,SocketError};
fn main() i64 {
    let size:u64=123;
    let peer:u64=1108152156240;
    let message=datagram(size,peer);
    if message.count()!=123 || size!=123 || peer!=1108152156240 { return 1; }
    let sender=message.sender();
    if sender.ipv4_bits()!=16909060 || sender.port()!=80 { return 2; }
    let empty=datagram(0,0);
    let zero=empty.sender();
    if empty.count()!=0 || zero.ipv4_bits()!=0 || zero.port()!=0 { return 3; }
    let max=datagram(65535,281474976710655);
    let broadcast=max.sender();
    if max.count()!=65535 || broadcast.ipv4_bits()!=4294967295 || broadcast.port()!=65535 { return 4; }
    let code:i64=-7;
    let error=SocketError::Os(code);
    let total=0;
    match error { SocketError::Os(value)=>{if value!=-7{return 5;}total=20;},_=>{return 6;} }
    let address=SocketError::AddressInUse;
    match address {SocketError::AddressInUse=>{total+=10;},_=>{return 7;}}
    let refused=SocketError::ConnectionRefused;
    match refused {SocketError::ConnectionRefused=>{total+=8;},_=>{return 8;}}
    let large=SocketError::DatagramTooLarge;
    match large {SocketError::DatagramTooLarge=>{total+=4;},_=>{return 9;}}
    if code!=-7 { return 10; }
    return total;
}
"#);
    for args in [
        vec!["check", "datagram.crb"],
        vec!["build", "datagram.crb", "-o", "datagram"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("datagram")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn repeated_call_results_preserve_cleanup_and_restitution_on_success_and_propagation() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write(
        "retry.crb",
        r#"
use std::Result;
fn mark(code:read i64){
    let value=code;
    unchecked {
        let p=addrof(value);
        @c++(includes={"stdio.h","stdint.h"}){putchar(*static_cast<int64_t*>(${p}));}
    }
}
struct Token {
    counter:i64;
    new(counter:i64) { self.counter=counter; }
    fn address_check(self,remember:read bool) bool {
        let same=false;
        unchecked {
            let object=addrof(self);
            let output=addrof(same);
            @c++(includes={"stdint.h"}) {
                static uintptr_t expected=0;
                const uintptr_t actual=reinterpret_cast<uintptr_t>(${object});
                if(${remember}){expected=actual;}
                *static_cast<bool*>(${output})=expected==actual;
            }
        }
        return same;
    }
    fn clean(self) {
        let remember=false;
        if !self.address_check(remember) { let zero=0;let invalid=1/zero; }
        mark(self.counter+1);
    }
}
struct Failure {
    counter:i64;
    new(counter:i64) { self.counter=counter; }
    fn address_check(self,remember:read bool) bool {
        let same=false;
        unchecked {
            let object=addrof(self);
            let output=addrof(same);
            @c++(includes={"stdint.h"}) {
                static uintptr_t expected=0;
                const uintptr_t actual=reinterpret_cast<uintptr_t>(${object});
                if(${remember}){expected=actual;}
                *static_cast<bool*>(${output})=expected==actual;
            }
        }
        return same;
    }
    fn clean(self) {
        let remember=false;
        if !self.address_check(remember) { let zero=0;let invalid=1/zero; }
        mark(self.counter+1);
    }
}
fn step(counter:i64,left:i64,fail:read bool) Result<Token,Failure> {
    left-=1;
    let remember=true;
    if left==0 && fail {
        let error=Failure::new(counter);
        let recorded=error.address_check(remember);
        return Result::Err(error);
    }
    let token=Token::new(counter);
    counter+=1;
    let recorded=token.address_check(remember);
    return Result::Ok(token);
}
fn retry(counter:i64,left:i64,fail:read bool) Result<(),Failure> {
    loop {
        let token=step(counter,left,fail)?;
        if left==0 { return Result::Ok(()); }
    }
}
fn main() i64 {
    let counter=0;
    let left=3;
    let fail=false;
    { let result=retry(counter,left,fail);
      match result { Result::Ok(done)=>{}, _=>{return 1;} }
    }
    if counter!=3 || left!=0 || fail { return 2; }
    left=4;
    fail=true;
    { let result=retry(counter,left,fail);
      match result {
        Result::Err(error)=>{if error.counter!=6{return 3;}},
        _=>{return 4;}
      }
    }
    if counter!=6 || left!=0 || !fail { return 5; }
    return 42;
}
"#,
    );
    for args in [
        vec!["check", "retry.crb"],
        vec!["build", "retry.crb", "-o", "retry"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    let output = Command::new(t.0.join("retry")).output().unwrap();
    assert_eq!(output.status.code(), Some(42));
    // Three successful attempts, three retries and one propagated failure.
    assert_eq!(output.stdout, [1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn nested_error_payload_with_a_temporary_field_stops_before_planning() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write(
        "nested_error.crb",
        include_str!("../docs/reproducers/ownership-nested-error.crb"),
    );
    let output = t
        .command()
        .env("CORBO_STDLIB_DIR", &stdlib)
        .args(["build", "nested_error.crb", "-o", "nested_error"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostic.contains("ownership") && diagnostic.contains("CORE-07"),
        "{diagnostic}"
    );
    assert!(!t.0.join("nested_error").exists());
    assert!(!t.0.join("nested_error.cpp").exists());
}

#[test]
fn repeated_escape_stops_at_planning_without_publishing_a_binary() {
    let t = Temp::new();
    t.write(
        "escape.crb",
        concat!(
            "struct Leaf{n:u64;new(){self.n=1;}}struct Holder{leaf:Leaf;}",
            "fn leaf()Leaf{return Leaf::new();}",
            "fn repeat(holder:Holder,n:i64){while n>0{if n>1{holder.leaf=leaf();}n-=1;}}",
            "fn main(){}"
        ),
    );
    let result = t.run(&["build", "escape.crb", "-o", "escape"]);
    assert!(!result.status.success());
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert!(
        diagnostic.contains("memory planning") && diagnostic.contains("E0602"),
        "{diagnostic}"
    );
    assert!(!t.0.join("escape").exists());
    assert!(!t.0.join("escape.cpp").exists());
}

#[test]
fn finite_sequence_push_and_retained_cleanup_build_through_the_driver() {
    for (source, cleanups) in [
        (include_str!("../docs/reproducers/sequence-push.crb"), 0),
        (
            include_str!("../docs/reproducers/sequence-push-retained.crb"),
            1,
        ),
    ] {
        let t = Temp::new();
        t.write("push.crb", source);
        success(t.run(&["check", "push.crb"]));
        success(t.run(&["build", "push.crb", "-o", "push"]));
        let output = Command::new(t.0.join("push")).output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, vec![1; cleanups]);
        success(t.run(&["emit-cpp", "push.crb", "-o", "push.cpp"]));
        assert!(t.0.join("push.cpp").exists());
    }
}

#[test]
fn raw_byte_push_and_index_execute_through_the_driver() {
    let t = Temp::new();
    t.write("raw.crb", "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn append(values:[u8],item:retain u8){values.push(item);}fn main()i64{let bytes=Bytes::new();append(bytes.data,7);if bytes.data[0]!=7{return 1;}return 42;}");
    success(t.run(&["check", "raw.crb"]));
    success(t.run(&["build", "raw.crb", "-o", "raw"]));
    success(t.run(&["emit-cpp", "raw.crb", "-o", "raw.cpp"]));
    assert_eq!(
        Command::new(t.0.join("raw")).status().unwrap().code(),
        Some(42)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn migrated_std_darwin_descriptor_metadata_seek_close_and_errors_run_natively() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write(
        "descriptors.crb",
        r#"
use std::sys::unix::native::{stats,seek,close,sync_all,unsupported_permissions};
fn main() i64 {
    let fd:i64=-1;
    unchecked {
        let output=addrof(fd);
        @c++(includes={"stdio.h","unistd.h","stdint.h","stdlib.h"}) {
            FILE* file=tmpfile();
            if(!file){abort();}
            const int handle=dup(fileno(file));
            fclose(file);
            if(handle<0 || ::write(handle,"corbo",5)!=5){abort();}
            *static_cast<int64_t*>(${output})=handle;
        }
    }
    let original=fd;
    let (status,size,permissions)=stats(fd);
    if status!=0 || size!=5 || permissions>511 || fd!=original {return 1;}
    let (begin_status,begin)=seek(fd,0,0);
    if begin_status!=0 || begin!=0 {return 2;}
    let (move_status,moved)=seek(fd,3,1);
    if move_status!=0 || moved!=3 {return 3;}
    let (end_status,end)=seek(fd,-1,2);
    if end_status!=0 || end!=4 {return 4;}
    let invalid:i64=9223372036854775807;
    let (bad_status,bad_size,bad_permissions)=stats(invalid);
    if bad_status>=0 || bad_size!=0 || bad_permissions!=0 {return 5;}
    let (bad_seek,bad_position)=seek(fd,0,invalid);
    if bad_seek>=0 || bad_position!=0 || sync_all(invalid)>=0 {return 6;}
    if unsupported_permissions()!=-45 {return 7;}
    close(fd);
    let (closed_status,closed_size,closed_permissions)=stats(fd);
    if closed_status>=0 || closed_size!=0 || closed_permissions!=0 {return 8;}
    return 42;
}
"#,
    );
    for args in [
        vec!["check", "descriptors.crb"],
        vec!["build", "descriptors.crb", "-o", "descriptors"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("descriptors"))
            .status()
            .unwrap()
            .code(),
        Some(42)
    );
}

#[test]
fn sequence_partial_regions_execute_and_overlap_still_stops_the_driver() {
    let t = Temp::new();
    t.write("partial.crb", "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn inspect(data:[u8]){let first:=data[0];let middle:=data[1..3];let last=data[3];}fn main(){let bytes=Bytes::new();bytes.data.push(1);bytes.data.push(2);bytes.data.push(3);bytes.data.push(4);inspect(bytes.data);}");
    success(t.run(&["check", "partial.crb"]));
    success(t.run(&["build", "partial.crb", "-o", "partial"]));
    success(t.run(&["emit-cpp", "partial.crb", "-o", "partial.cpp"]));
    assert!(
        Command::new(t.0.join("partial"))
            .status()
            .unwrap()
            .success()
    );
    t.write(
        "overlap.crb",
        "fn inspect(data:[u8]){let held:=data[0..3];let overlapping:=data[2];}fn main(){}",
    );
    let result = t.run(&["check", "overlap.crb"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("ownership"));
}

#[test]
fn migrated_std_byte_equality_uses_sequence_primitives_through_native_execution() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write(
        "bytes.crb",
        r#"
use std::bytes::content_eq;
#(datastack:region_size=1K)
struct Bytes { data:[u8]; new(){} }
fn three(a:retain u8,b:retain u8,c:retain u8) Bytes {
    let value=Bytes::new();
    value.data.push(a);value.data.push(b);value.data.push(c);
    return value;
}
fn main() i64 {
    let empty=Bytes::new();let also_empty=Bytes::new();
    if !content_eq(empty.data,also_empty.data) { return 1; }
    if empty.data.len()!=0 || empty.data.capacity()!=1024 { return 2; }
    let a=three(1,2,3);let b=three(1,2,3);
    if !content_eq(a.data,b.data) { return 3; }
    if a.data.len()!=3 || a.data.capacity()!=1024 { return 4; }
    let first=three(9,2,3);let middle=three(1,9,3);let last=three(1,2,9);
    if content_eq(a.data,first.data) { return 5; }
    if content_eq(a.data,middle.data) { return 6; }
    if content_eq(a.data,last.data) { return 7; }
    if content_eq(a.data,empty.data) { return 8; }
    {
        let left:=a.data[1..3];let right:=b.data[1..3];
        if left.len()!=2 || left.capacity()!=2 { return 9; }
        if !content_eq(left,right) { return 10; }
    }
    if a.data.len()!=3 || a.data.capacity()!=1024 { return 11; }
    {
        let left:=a.data[1..1];let right:=b.data[2..2];
        if left.len()!=0 || left.capacity()!=0 { return 12; }
        if !content_eq(left,right) { return 13; }
    }
    return 42;
}
"#,
    );
    for args in [
        vec!["check", "bytes.crb"],
        vec!["emit-cpp", "bytes.crb", "-o", "bytes.cpp"],
        vec!["build", "bytes.crb", "-o", "bytes"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("bytes")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn migrated_std_hex_encodes_decodes_and_preserves_output_on_errors() {
    let t = Temp::new();
    let stdlib = t.0.join("stdlib");
    t.write(
        "stdlib/result.crb",
        include_str!("../stdlib/src/result.crb"),
    );
    t.write(
        "stdlib/encoding/hex/hex.crb",
        include_str!("../docs/reproducers/std-hex/hex.crb"),
    );
    t.write(
        "hex.crb",
        include_str!("../docs/reproducers/std-hex/client.crb"),
    );
    success(
        t.command()
            .env("CORBO_STDLIB_DIR", &stdlib)
            .args(["build", "hex.crb", "-o", "hex"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        Command::new(t.0.join("hex")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn hex_candidate_keeps_all_placement_proofs_through_native_build() {
    let t = Temp::new();
    let stdlib = t.0.join("stdlib");
    t.write(
        "stdlib/result.crb",
        include_str!("../stdlib/src/result.crb"),
    );
    t.write(
        "stdlib/encoding/hex/hex.crb",
        include_str!("../docs/reproducers/std-hex/hex.crb"),
    );
    t.write(
        "isolated.crb",
        include_str!("../docs/reproducers/std-hex/isolated.crb"),
    );
    let output = t
        .command()
        .env("CORBO_STDLIB_DIR", &stdlib)
        .env("CORBO_TIMINGS", "1")
        .args(["build", "isolated.crb", "-o", "isolated"])
        .output()
        .unwrap();
    let stages = timing_stages(&output.stderr);
    success(output);
    assert_eq!(stages.iter().filter(|s| *s == "grammar.network").count(), 1);
    assert_eq!(stages.iter().filter(|s| *s == "cst").count(), 3);
    assert!(
        stages.iter().position(|s| s == "grammar.network") < stages.iter().position(|s| s == "cst")
    );
    assert!(t.0.join("isolated").exists());
    assert_eq!(
        Command::new(t.0.join("isolated")).status().unwrap().code(),
        Some(0)
    );
}

fn stage_binary_candidate(t: &Temp) -> PathBuf {
    t.write(
        "stdlib/result.crb",
        include_str!("../stdlib/src/result.crb"),
    );
    t.write(
        "stdlib/encoding/binary/binary.crb",
        include_str!("../docs/reproducers/std-binary/binary.crb"),
    );
    t.0.join("stdlib")
}

#[test]
fn migrated_std_binary_bytes_and_booleans_use_shared_storage_and_error_contracts() {
    let t = Temp::new();
    let stdlib = stage_binary_candidate(&t);
    t.write(
        "binary.crb",
        include_str!("../docs/reproducers/std-binary/client.crb"),
    );
    for args in [
        vec!["check", "binary.crb"],
        vec!["emit-cpp", "binary.crb", "-o", "binary.cpp"],
        vec!["build", "binary.crb", "-o", "binary"],
    ] {
        success(
            t.command()
                .env("CORBO_STDLIB_DIR", &stdlib)
                .args(args)
                .output()
                .unwrap(),
        );
    }
    assert_eq!(
        Command::new(t.0.join("binary")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn guarded_empty_binary_input_runs_but_unconditional_access_stops_before_planning() {
    let t = Temp::new();
    let stdlib = stage_binary_candidate(&t);
    t.write(
        "guard.crb",
        include_str!("../docs/reproducers/std-binary/empty.crb"),
    );
    success(
        t.command()
            .env("CORBO_STDLIB_DIR", &stdlib)
            .args(["check", "stdlib/encoding/binary/binary.crb"])
            .output()
            .unwrap(),
    );
    let result = t
        .command()
        .env("CORBO_STDLIB_DIR", &stdlib)
        .args(["build", "guard.crb", "-o", "guard"])
        .output()
        .unwrap();
    success(result);
    assert_eq!(
        Command::new(t.0.join("guard")).status().unwrap().code(),
        Some(42)
    );
    t.write("invalid.crb", "#(datastack:region_size=1K)struct Bytes{data:[u8];new(){}}fn main(){let bytes=Bytes::new();let bad=bytes.data[0];}");
    let result = t.run(&["build", "invalid.crb", "-o", "invalid"]);
    assert!(!result.status.success());
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert!(
        diagnostic.contains("ownership") && diagnostic.contains("E0410"),
        "{diagnostic}"
    );
    assert!(!t.0.join("invalid").exists());
}

#[test]
fn conditional_acquisitions_preserve_all_four_native_source_choices_and_restitution() {
    let t = Temp::new();
    t.write(
        "choices.crb",
        r#"
struct Item { value:i64; new(value:read i64){self.value=value;} }
fn choose(flag:read bool,a:Item,b:Item)Item  from a | b { if flag{return a;}return b; }
fn scenario(g:read bool,h:read bool)i64 {
    let a=Item::new(10);let b=Item::new(20);let c=Item::new(30);let d=Item::new(40);
    {
        let x=choose(g,a,b);let y=choose(h,c,d);
        x.value+=5;y.value+=7;
    }
    if g {let available=b.value;}else{let available=a.value;}
    if h {let available=d.value;}else{let available=c.value;}
    return a.value+2*b.value+3*c.value+4*d.value-300;
}
fn main()i64 {
    let g=false;let h=false;
    unchecked {
        let gp=addrof(g);let hp=addrof(h);
        @c++(includes={"stdlib.h"}) {
            *static_cast<bool*>(${gp})=getenv("CORBO_CHOICE_G")!=nullptr;
            *static_cast<bool*>(${hp})=getenv("CORBO_CHOICE_H")!=nullptr;
        }
    }
    return scenario(g,h);
}
"#,
    );
    for args in [
        vec!["check", "choices.crb"],
        vec!["emit-cpp", "choices.crb", "-o", "choices.cpp"],
        vec!["build", "choices.crb", "-o", "choices"],
    ] {
        success(t.run(&args));
    }
    for (g, h) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut command = Command::new(t.0.join("choices"));
        command
            .env_remove("CORBO_CHOICE_G")
            .env_remove("CORBO_CHOICE_H");
        if g {
            command.env("CORBO_CHOICE_G", "1");
        }
        if h {
            command.env("CORBO_CHOICE_H", "1");
        }
        // Normalize the checksum to the process exit-code range. The four
        // expected sums are distinct and check the exact restituted sources.
        assert_eq!(
            command.status().unwrap().code(),
            Some(if g { 5 } else { 10 } + if h { 21 } else { 28 }),
            "g={g}, h={h}"
        );
    }

    // A broad contract leaves both possible inputs unavailable while the
    // result lives. Keep the historical accesses as a negative fixture.
    t.write(
        "masked.crb",
        include_str!("../docs/reproducers/ownership-canbe/expanded-guards-return-contracts.crb"),
    );
    let masked = t.run(&["check", "masked.crb"]);
    assert!(!masked.status.success());
    assert!(String::from_utf8_lossy(&masked.stderr).contains("E0402"));

    // Keep the larger reproducer with declared return sources. Its numeric verification
    // branches previously exceeded practical ownership analysis time (OWN-013).
    t.write(
        "expanded.crb",
        include_str!("../docs/reproducers/ownership-canbe/expanded-after-restitution.crb"),
    );
    success(t.run(&["build", "expanded.crb", "-o", "expanded"]));
    for (g, h) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut command = Command::new(t.0.join("expanded"));
        command
            .env_remove("CORBO_CHOICE_G")
            .env_remove("CORBO_CHOICE_H");
        if g {
            command.env("CORBO_CHOICE_G", "1");
        }
        if h {
            command.env("CORBO_CHOICE_H", "1");
        }
        assert_eq!(command.status().unwrap().code(), Some(42), "g={g}, h={h}");
    }
}

#[test]
fn a_call_cannot_widen_a_byte_range_or_grow_a_read_input() {
    let t = Temp::new();
    for (contract, body) in [
        ("read ", "observe(bytes.data); let invalid=bytes.data[0];"),
        (
            "",
            "bytes.data.push(7); let first:=bytes.data[0..1]; observe(first); let invalid=first[1];",
        ),
    ] {
        t.write(
            "bounds.crb",
            &format!(
                r#"
            #(datastack:region_size=1K)
            struct Bytes {{ data:[u8]; new(){{}} }}
            fn observe(data:{contract}[u8]) {{}}
            fn main() {{ let bytes=Bytes::new(); {body} }}
        "#
            ),
        );
        let result = t.run(&["check", "bounds.crb"]);
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success(), "{body}");
        assert!(
            diagnostic.contains("E0410"),
            "{body} {diagnostic}"
        );
    }
}

mod scoped_handles {
    use super::*;

    fn compile(source: &str, native: bool) -> (Temp, Output) {
        let t = Temp::new();
        t.write("handle.crb", source);
        let mut command = t.command();
        command.env(
            "CORBO_STDLIB_DIR",
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src"),
        );
        command.args(if native {
            &["build", "handle.crb", "-o", "client"][..]
        } else {
            &["check", "handle.crb"][..]
        });
        let result = command.output().unwrap();
        (t, result)
    }

    fn reject(source: &str, expected: &str) {
        let (_, output) = compile(source, false);
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && message.contains(expected),
            "{source}\n{message}"
        );
    }

    fn execute(source: &str, trace: &[u8]) {
        let (t, result) = compile(source, true);
        success(result);
        let output = Command::new(t.0.join("client")).output().unwrap();
        assert_eq!(output.status.code(), Some(42), "{source}\n{output:?}");
        assert_eq!(output.stdout, trace);
    }

    #[test]
    fn into_static_requires_exclusive_consumption_and_unchecked_access() {
        for (body, code) in [
            (
                "unchecked { let key = h.into_static(); h.free(); }",
                "E0401",
            ),
            ("let key = h.into_static();", "E0305"),
            (
                "let temp := h; unchecked { let key = temp.into_static(); }",
                "E0404",
            ),
            (
                "if let value := *h { unchecked { let key = h.into_static(); } }",
                "E0402",
            ),
            ("unchecked { let key = runtime::into_static(h); }", "E0201"),
            (
                "unchecked { let key = h.into_static(); let key2 = h.into_static(); }",
                "E0401",
            ),
        ] {
            reject(
                &format!(
                    "use std::WeakHandler; fn main() {{ let h = WeakHandler<i64>::new(7); {body} }}"
                ),
                code,
            );
        }
    }

    #[test]
    fn weak_handler_shares_a_const_identity_across_realms() {
        execute(include_str!("../stdlib/tests/weak_handler.crb"), &[42, 43]);
    }

    #[test]
    fn weak_handler_drop_leaves_the_target_alive_for_cpp() {
        execute(
            r#"
            use std::WeakHandler;
            struct Thing {
                v:i64;
                pub new(n:i64){ self.v=n; }
                fn clean(self){
                    unchecked {
                        let p=addrof(self.v);
                        @c++(includes={"stdio.h"}) {putchar(*static_cast<int64_t*>(${p}));}
                    }
                }
            }
            fn keep(h:WeakHandler<Thing>){
                unchecked {
                    let p=addrof(h);
                    @c++ {
                        struct Thing;
                        static const auto saved=corbo::StaticAddress<Thing>::load(${p});
                        static bool seen=false;
                        if (seen && !corbo::free(saved)) std::abort();
                        seen=true;
                    }
                }
            }
            fn main() i64 {
                { let h=WeakHandler<Thing>::new(65); keep(h); }
                let h=WeakHandler<Thing>::new(66);
                keep(h);
                h.free();
                return 42;
            }
        "#,
            b"AB",
        );
    }

    #[test]
    fn weak_handler_generic_construction_in_a_loop() {
        execute(
            r#"
            use std::WeakHandler;
            #(type:T)
            fn make(value:T) WeakHandler<T> { return WeakHandler<T>::new(value); }
            fn main() i64 {
                let i=0;
                while i<3 {
                    let h=make(i);
                    if let y:=*h { if y!=i {return 1;} } else {return 2;}
                    h.free();
                    i+=1;
                }
                return 42;
            }
        "#,
            &[],
        );
    }

    #[test]
    fn weak_handler_keeps_growing_regions_in_the_independent_segment() {
        execute(
            r#"
            use std::WeakHandler;
            #(datastack:region_size=1K)
            struct Data {
                bytes:[u8];
                pub new(){self.bytes.push(42);}
            }
            fn make() WeakHandler<Data> {return WeakHandler<Data>::new();}
            fn main() i64 {
                let h=make();
                if let x:=*h {
                    if x.bytes[0]!=42 {return 1;}
                    x.bytes.push(9);
                } else {return 2;}
                if let x:=*h {if x.bytes[1]!=9 {return 3;}}
                h.free();
                return 42;
            }
        "#,
            &[],
        );
    }

    #[test]
    fn weak_handler_replacement_cannot_attach_shorter_lived_storage() {
        let definitions = r#"
            use std::WeakHandler;
            struct Child { value:i64; pub new(n:i64){ self.value=n; } }
            struct Data { child:Child; pub new(){ self.child=Child::new(1); } }
        "#;
        for (helper, change) in [
            ("", "if let x:=*h { x.child=Child::new(42); }"),
            (
                "fn replace(x:Data){x.child=Child::new(42);}",
                "if let x:=*h {replace(x);}",
            ),
            (
                "fn replace(h:WeakHandler<Data>){if let x:=*h {x.child=Child::new(42);}}",
                "replace(h);",
            ),
        ] {
            reject(
                &format!(
                    "{definitions} {helper} fn main(){{let h=WeakHandler<Data>::new();{change} h.free();}}"
                ),
                "a replacement in independent storage",
            );
        }
        execute(
            &format!(
                "{definitions} fn main() i64 {{
            let h=WeakHandler<Data>::new();
            if let x:=*h {{x.child.value=42;}}
            if let y:=*h {{if y.child.value!=42 {{return 1;}}}}
            h.free();
            return 42;
        }}"
            ),
            &[],
        );
    }

    #[test]
    fn weak_handler_requires_conditional_access_and_an_independent_target() {
        for (case, expected) in [
            (
                "fn main() {let h=WeakHandler<i64>::new(42); if let x := *h { h.free(); x+=1; }}",
                "E0402",
            ),
            (
                "struct Local: !send { pub new() {} } fn main(){let h=WeakHandler<Local>::new();}",
                "E0309",
            ),
            (
                "struct Bound: scope { pub new() {} } fn main(){let h=WeakHandler<Bound>::new();}",
                "scope-bound",
            ),
            (
                "use std::Option; struct Fake: storage<i64>(data) {data:StaticAddress<i64>; alias new = !auto new; pub fn deref_opt(self) Option<i64> from self {return Some(5);} } fn main(){let a=Fake::new(1);let x=*a;}",
                "E0411",
            ),
            (
                "struct Bad: storage<i64>(data) {data:StaticAddress<i64>; alias new = !auto new;} fn main(){}",
                "requires deref_opt",
            ),
            (
                "fn main(){let h=WeakHandler<i64>::new(1); let n=h.data;}",
                "with deref_opt",
            ),
            (
                "fn main(){let h=WeakHandler<i64>::new(1); runtime::free(h);}",
                "E0201",
            ),
            (
                "fn main(){let h=WeakHandler<i64>::new(1); if let x := *h { if let y := *h {y+=1;} x+=1; }}",
                "E0402",
            ),
            (
                "struct Data{pub new(){}} fn main(){let h=WeakHandler<Data>::new(); if let x := *h {let y=x;} }",
                "E0404",
            ),
            (
                "struct Bound: scope {pub new(){}} struct Wrapper{b:Bound;pub new(){self.b=Bound::new();}} fn main(){let h=WeakHandler<Wrapper>::new();}",
                "scope-bound",
            ),
            (
                "struct N{v:i64;pub new(){self.v=42;}} struct Data{n:N; pub new(n:retain N) from n {self.n=n;}} fn make() WeakHandler<Data>{let a=N::new();return WeakHandler<Data>::new(a);} fn main() i64{ let h=make(); if let x:=*h {if x.n.v!=42{return 1;}}else{return 2;} h.free(); return 42;}",
                "independent construction cannot keep",
            ),
        ] {
            reject(&format!("use std::WeakHandler; {case}"), expected);
        }
    }

    // Same construction and storage relationships as subdb's dispatcher.crb.
    const DISPATCHER_TABLE: &str = r#"
        #(datastack:region_size=4K)
        use std::Vector;
        use std::sync::MutexState;

        enum SlotState { Unallocated, Busy }
        struct Slot {
            position: usize;
            state: SlotState;
            new() { self.position = 0; self.state = SlotState::Unallocated; }
        }
        struct GroupMetadata { cursor: usize; }
        struct Dispatcher {
            offset: usize;
            cursor: usize;
            buffer: [Slot; 16];
            new() {
                self.offset = 40;
                self.cursor = 0;
                self.buffer = [Slot::new(); 16];
            }
            fn bump(self) { self.offset += 1; }
            fn clean(self) { guarantee(self.offset == 42); }
        }
        struct Table {
            groups: Vector<GroupMetadata>;
            dispatcher: Dispatcher;
            mutex_state: MutexState<Dispatcher>;
            new() {
                self.groups = Vector<GroupMetadata>::new();
                self.dispatcher = Dispatcher::new();
                self.mutex_state = MutexState<Dispatcher>::new(self.dispatcher);
            }
            fn update(self) {
                let mutex = self.mutex_state.mutex();
                let guard = mutex.lock();
                guard.bump();
            }
        }
        fn main() i64 {
            let source = Table::new();
            let table = source;
            guarantee(table.groups.len() == 0);
            table.update();
            let mutex = table.mutex_state.mutex();
            let guard = mutex.lock();
            guard.bump();
            guarantee((*guard).offset == 42);
            return 42;
        }
    "#;

    #[test]
    fn scoped_field_table_keeps_one_dispatcher_through_move_lock_and_cleanup() {
        execute(DISPATCHER_TABLE, &[]);
    }

    #[test]
    fn scoped_field_nested_table_survives_async_lock_and_suspension() {
        execute(
            r#"
            use std::babi;
            use std::sync::asyn::MutexState;

            struct Dispatcher {
                count: i64;
                new() { self.count = 40; }
                fn bump(self) { self.count += 2; }
            }
            struct Table {
                dispatcher: Dispatcher;
                mutex_state: MutexState<Dispatcher>;
                new() {
                    self.dispatcher = Dispatcher::new();
                    self.mutex_state = MutexState<Dispatcher>::new(self.dispatcher);
                }
            }
            struct Wrapper {
                table: Table;
                new() { self.table = Table::new(); }
            }
            async fn update() i64 {
                let w = Wrapper::new();
                let mutex = w.table.mutex_state.mutex();
                let guard = mutex.lock().await;
                yield;
                guard.bump();
                return (*guard).count + 0;
            }
            fn main() i64 {
                let task = babi::spawn(update());
                return task.join();
            }
        "#,
            &[],
        );
    }

    #[test]
    fn scoped_field_masks_direct_access_in_callers_and_methods() {
        for source in [
            DISPATCHER_TABLE.replace("table.update();", "table.dispatcher.bump();"),
            DISPATCHER_TABLE.replace(
                "let mutex = self.",
                "self.dispatcher.bump(); let mutex = self.",
            ),
            DISPATCHER_TABLE.replace(
                "table.update();",
                "table.update(); table.dispatcher = Dispatcher::new();",
            ),
        ] {
            reject(&source, "E0402");
        }
    }

    #[test]
    fn scoped_field_uses_the_destination_but_never_extends_a_local() {
        let header = r#"
            use std::Handle;
            struct Holder {
                handle: Handle<i64>;
                new(n: i64) from n { self.handle = Handle::new(n); }
            }
        "#;
        let main = r#"
            fn main() i64 {
                let n = 40;
                {
                    let h = Holder::new(n);
                    let value := *h.handle;
                    value += 2;
                }
                return n;
            }
        "#;
        execute(&format!("{header}{main}"), &[]);
        reject(
            &format!("{header}{}", main.replace("value += 2;", "n += 2;")),
            "E0402",
        );
        let named = header.replace(
            "self.handle = Handle::new(n);",
            "let h = Handle::new(n); self.handle = h;",
        );
        // Isolate the invalid installation. No later dereference should be
        // needed to detect that the named local would escape.
        reject(
            &format!("{named} fn main() {{ let n = 40; let h = Holder::new(n); }}"),
            "E0403",
        );
        let local = header.replace("n: i64) from n {", ") { let n = 40;");
        reject(
            &format!("{local} fn main() {{ let h = Holder::new(); }}"),
            "E0408",
        );
    }

    #[test]
    fn scoped_field_requires_initialization_and_keeps_external_masks_separate() {
        let header = r#"
            use std::Handle;
            struct Pair {
                original: i64;
                held: Handle<i64>;
                new() {
                    self.original = 40;
                    self.held = Handle::new(self.original);
                }
            }
        "#;
        let main = "fn main() { let pair = Pair::new(); }";
        reject(
            &format!("{}{main}", header.replace("self.original = 40;", "")),
            "E0415",
        );
        reject(
            &format!(
                "{header} fn main() {{ let pair = Pair::new();
            let loan := *pair.held; let moved = pair; loan += 2; }}"
            ),
            "E0402",
        );
    }

    #[test]
    fn scoped_field_limits_follow_direct_nested_construction() {
        let source = r#"
            struct Ticket: scope { new() {} }
            struct Inner { item: Ticket; new() { self.item = Ticket::new(); } }
            struct Outer { inner: Inner; new() { self.inner = Inner::new(); } }
            fn make() scope Outer { return Outer::new(); }
            fn main() i64 { let value = make(); return 42; }
        "#;
        execute(source, &[]);
        reject(
            &source.replace(
                "return Outer::new();",
                "let value = Outer::new(); return value;",
            ),
            "E0403",
        );
    }

    #[test]
    fn scoped_field_settles_before_its_target_even_in_reverse_declaration_order() {
        let source = r#"
            use std::Handle;
            struct Pair {
                held: Handle<i64>;
                original: i64;
                new() {
                    self.original = 40;
                    self.held = Handle::new(self.original);
                }
            }
            fn make() scope Pair { return Pair::new(); }
            fn main() i64 {
                let pair = make();
                let n := *pair.held;
                n += 2;
                return n + 0;
            }
        "#;
        execute(source, &[]);
        reject(
            &source.replace("return n + 0;", "return pair.original + 0;"),
            "E0402",
        );
    }

    #[test]
    fn fixed_array_of_handles_keeps_external_masks_until_cleanup() {
        let source = r#"
            use std::Handle;
            struct File {
                value: i64;
                new() { self.value = 41; }
                fn increment(self) { self.value += 1; }
            }
            fn main() i64 {
                let a = File::new();
                let b = File::new();
                {
                    let items = [Handle::new(a), Handle::new(b)];
                    let index: usize = 1;
                    let selected := items[index];
                    selected.increment();
                }
                return b.value + 0;
            }
        "#;
        execute(source, &[]);
        let conflict = source.replace("selected.increment();", "b.increment();");
        reject(&conflict, "E0402");
    }

    #[test]
    fn fixed_array_in_an_absent_option_does_not_expand_during_check() {
        success(compile(r#"
            use std::{Option, Result};
            use std::io::FileError;
            pub struct Table {
                pub async fn row_group_data(group_number: usize) Result<Option<[u8; 4096]>, FileError> {
                    Ok(None)
                }
            }
        "#, false).1);
    }

    mod indexed_receivers {
        use super::*;

        const SLOT: &str = r#"
            enum State { Available, Busy, Consumed }
            struct Slot {
                state: State;
                new() { self.state = State::Available; }
                fn reset(self) { self.state = State::Consumed; }
            }
        "#;

        #[test]
        fn constructor_infers_vector_element_from_field() {
            execute(
                r#"
                #(datastack:region_size=4K)
                use std::Vector;
                struct Group { n: i64; }
                struct Table {
                    groups: Vector<Group>;
                    new() { self.groups = Vector::new(); }
                }
                fn main() i64 {
                    let table = Table::new();
                    if table.groups.len() == 0 { return 42; }
                    return 0;
                }
            "#,
                &[],
            );
        }

        #[test]
        fn runtime_index_selects_the_receiver_before_combining_tag_facts() {
            execute(
                r#"
                #(datastack:region_size=4K)
                use std::Vector;

                enum SlotState { Unallocated, Available, Busy, Consumed }

                struct Slot {
                    state: SlotState;
                    position: usize;

                    new() {
                        self.state = SlotState::Available;
                        self.position = 41;
                    }

                    pub fn reset(self) {
                        self.position += 1;
                        self.state = SlotState::Unallocated;
                    }
                }

                struct GroupMetadata { n: i64; }
                struct Table {
                    groups: Vector<GroupMetadata>;
                    buffer: [Slot; 16];

                    new() {
                        self.groups = Vector::new();
                        self.buffer = [Slot::new(); 16];
                    }

                    fn check(self) i64 {
                        for index in 0..self.buffer.len() {
                            if self.buffer[index].state == SlotState::Available {
                                self.buffer[index].reset();
                            }
                        }
                        let last := self.buffer[15];
                        if last.state != SlotState::Unallocated { return 1; }
                        if last.position == 42 { return 42; }
                        return 2;
                    }
                }

                fn main() i64 {
                    let table = Table::new();
                    return table.check();
                }
                "#,
                &[],
            );
        }

        #[test]
        fn indexed_call_selects_one_slot_and_equality_keeps_both_values_live() {
            execute(
                &format!(
                    r#"{SLOT}
                struct Dispatcher {{
                    buffer: [Slot; 2];
                    new() {{ self.buffer = [Slot::new(); 2]; }}
                    fn check(self, index: usize) i64 {{
                        if self.buffer[index].state != State::Available {{ return 1; }}
                        self.buffer[index].reset();
                        if self.buffer[index].state != State::Consumed {{ return 2; }}
                        if self.buffer[1].state == State::Available {{ return 42; }}
                        return 0;
                    }}
                }}
                fn main() i64 {{
                    let d = Dispatcher::new();
                    return d.check(0);
                }}
            "#
                ),
                &[],
            );
        }

        #[test]
        fn repeated_tag_writes_through_temporary_and_yielded_slots_restitute() {
            execute(
                &format!(
                    r#"{SLOT}
                fn main() i64 {{
                    let slots = [Slot::new(); 2];
                    for i in 0..slots.len() {{
                        let slot := slots[i];
                        if slot.state == State::Available {{ slot.state = State::Busy; }}
                    }}
                    for slot in slots {{
                        if slot.state != State::Busy {{ return 1; }}
                        slot.reset();
                    }}
                    match slots[1].state {{
                        State::Consumed => {{ return 42; }},
                        _ => {{ return 0; }}
                    }}
                }}
            "#
                ),
                &[],
            );
        }

        #[test]
        fn specialized_call_and_repeated_local_construction() {
            execute(
                r#"
                enum State { Free, Busy }
                struct Slot {
                    new() {}
                    #(type:T) fn get(self, val: T) T from val { return val; }
                }
                fn main() i64 {
                    let slots = [Slot::new(); 2];
                    let state = State::Free;
                    for i in 0..2 { state = State::Busy; }
                    if state == State::Busy { return slots[1].get<i64>(42); }
                    return 0;
                }
            "#,
                &[],
            );
        }

        #[test]
        fn indexed_calls_and_enum_comparison_preserve_restrictions() {
            reject(
                &format!(
                    "{SLOT} fn use_slot(slots: [Slot; 2], i: usize) {{ let slot = slots[i]; slot.reset(); }}"
                ),
                "E0404",
            );
            reject(
                &format!(
                    "{SLOT} fn reset(slots: read [Slot; 2], i: usize) {{ slots[i].reset(); }}"
                ),
                "E0501",
            );
            reject(
                "enum A { V } enum B { V } fn main() { if A::V == B::V {} }",
                "E0306",
            );
            reject(
                "enum A { V, W(i64) } fn main() { if A::V != A::V {} }",
                "E0306",
            );
        }
    }

    mod iteration {
        use super::*;

        const SLOT: &str = r#"
            struct Slot {
                n: i64;
                new(value: i64) { self.n = value; }
                fn bump(self) { self.n += 1; }
            }
        "#;

        fn run_counter(program: &str) {
            let count = r#"
                enum Maybe<T> { Some(T), #(?) None }
                struct Count {
                    n: i64;
                    new() { self.n = 0; }
                    fn next(self) Maybe<i64> {
                        if self.n == 2 { return Maybe::None; }
                        self.n += 1;
                        return Maybe::Some(20 + self.n);
                    }
                }
            "#;
            execute(&format!("{count}{program}"), &[]);
        }

        #[test]
        fn next_only_resumes_after_break_and_factory_takes_precedence() {
            run_counter(
                r#"
                struct Items {
                    new() {}
                    fn iter(self: read) Count { return Count::new(); }
                    fn next(self) Maybe<i64> { return Maybe::None; }
                }
                fn main() i64 {
                    let c = Count::new();
                    let total = 0;
                    for x in c { total += x; break; }
                    for x in c { total += x; }
                    let items = Items::new();
                    for x in items { total += x; }
                    return total - 44;
                }
            "#,
            );
        }

        #[test]
        fn generic_next_constraint_advances_the_concrete_cursor() {
            run_counter(
                r#"
                #(type:I with { fn next(self) Maybe<i64>; })
                fn sum(c: I) i64 {
                    let total = 0;
                    for x in c { total += x; }
                    return total - 1;
                }
                fn main() i64 {
                    let c = Count::new();
                    return sum(c);
                }
            "#,
            );
        }

        #[test]
        fn suspended_next_only_cursor_keeps_its_position() {
            run_counter(
                r#"
                use std::babi;
                async fn sum() i64 {
                    let c = Count::new();
                    let total = 0;
                    for x in c { yield; total += x; break; }
                    for x in c { total += x; }
                    return total - 1;
                }
                fn main() i64 {
                    let job = babi::spawn(sum());
                    return job.join();
                }
            "#,
            );
        }

        #[test]
        fn fixed_arrays_restitute_struct_elements_and_explicit_cursor_resumes() {
            execute(
                &format!(
                    "{SLOT} {}",
                    r#"
                struct Table {
                    buffer: [Slot; 2];
                    new() { self.buffer = [Slot::new(19); 2]; }
                    fn fill(self) { for slot in self.buffer { slot.bump(); } }
                }
                fn main() i64 {
                    let table = Table::new();
                    table.fill();
                    {
                        let cursor = table.buffer.iter();
                        if let first = cursor.next() { first.bump(); }
                        for slot in cursor { slot.bump(); }
                    }
                    return table.buffer[0].n + table.buffer[1].n;
                }
            "#
                ),
                &[],
            );
        }

        #[test]
        fn growing_storage_visits_initialized_prefix_and_restores_each_item() {
            execute(
                &format!(
                    "#(datastack:region_size=4K) {SLOT} {}",
                    r#"
                struct Slots: storage<Slot>(data) {
                    data: [Slot];
                    new() {}
                    alias push = new;
                    system fn offset(self) usize { return self.data.len() * Slot::SIZE; }
                }
                fn main() i64 {
                    let slots = Slots::new();
                    for slot in slots.data { return 1; }
                    slots.push(20);
                    slots.push(20);
                    for slot in slots.data { slot.bump(); }
                    return slots.data[0].n + slots.data[1].n;
                }
            "#
                ),
                &[],
            );
        }

        #[test]
        fn scalar_loops_use_fresh_cursors_and_zero_extent_is_empty() {
            execute(
                r#"
                fn main() i64 {
                    let empty: [i64; 0] = [];
                    for x in empty { return 1; }
                    let a = [1, 2, 3];
                    let total = 0;
                    for x in a { if x == 1 { continue; } total += x; break; }
                    for x in a { total += x; }
                    return total + 34;
                }
            "#,
                &[],
            );
            execute(
                r#"
                #(datastack:region_size=4K)
                struct Bytes { data: [i64]; new() {} }
                fn main() i64 {
                    let a = Bytes::new();
                    a.data.push(20);
                    a.data.push(22);
                    let total = 0;
                    let it = a.data.iter();
                    while let x = it.next() { total += x; }
                    return total + 0;
                }
            "#,
                &[],
            );
        }

        #[test]
        fn early_exit_restitutes_before_the_array_cleans_each_item_once() {
            execute(
                r#"
                struct Slot {
                    n: i64;
                    new(value: i64) { self.n = value; }
                    fn clean(self) { unchecked { @c++ { std::putchar(67); } } }
                }
                fn main() i64 {
                    let a = [Slot::new(20), Slot::new(21)];
                    for slot in a { slot.n += 1; break; }
                    return a[0].n + a[1].n;
                }
            "#,
                b"CC",
            );
        }

        const MAYBE_SLOT: &str = r#"
            enum Maybe { Some(Slot), #(?) None }
            fn get(x: Slot, ok: bool) Maybe from x {
                if ok { return Maybe::Some(x); }
                return Maybe::None;
            }
        "#;

        #[test]
        fn let_conditions_keep_inputs_masked_until_the_success_scope_ends() {
            for op in ["=", ":="] {
                let program = r#"
                    fn main() i64 {
                        let s = Slot::new(40);
                        if let y OP get(s, true) { y.bump(); }
                        if let y OP get(s, false) { return 1; } else { s.bump(); }
                        return s.n + 0;
                    }
                "#
                .replace("OP", op);
                execute(&format!("{SLOT}{MAYBE_SLOT}{program}"), b"");
                reject(
                    &format!(
                        "{SLOT}{MAYBE_SLOT}{}",
                        program.replace("y.bump();", "s.bump(); y.bump();")
                    ),
                    "E0402",
                );
            }
        }

        #[test]
        fn let_conditions_check_forwarded_successes_and_accept_independent_failures() {
            let code = format!(
                "{SLOT}{MAYBE_SLOT}{}",
                r#"
                fn forward(s: Slot) Maybe from s { return get(s, true); }
                fn main() i64 {
                    let s = Slot::new(41);
                    if let y := forward(s) { y.bump(); }
                    return s.n + 0;
                }
            "#
            );
            execute(&code, b"");
            reject(
                &code.replace("get(s, true)", "get(Slot::new(41), true)"),
                "E0405",
            );
            reject(
                &code.replace("return Maybe::None;", "return Maybe::Some(Slot::new(1));"),
                "E0405",
            );
            let fresh = format!(
                "{SLOT}{MAYBE_SLOT}{}",
                r#"
                fn make() Maybe { return Maybe::Some(Slot::new(42)); }
                fn main() i64 {
                    if let item = make() { return item.n + 0; }
                    return 0;
                }
            "#
            );
            execute(&fresh, b"");
            reject(&fresh.replace("item = make()", "item := make()"), "E0405");
        }

        #[test]
        fn if_let_can_reacquire_the_same_stored_scalar_after_restitution() {
            let code = r#"
                enum Maybe { Some(i64), #(?) None }
                fn select(x: Maybe) Maybe from x { return x; }
                fn main() i64 {
                    let saved = Maybe::Some(41);
                    if let first := select(saved) { first += 1; }
                    if let second := select(saved) { return second + 0; }
                    return 0;
                }
            "#;
            execute(code, b"");
            reject(
                &code.replace("select(saved)", "select(Maybe::Some(41))"),
                "E0405",
            );
            reject(&code.replace("select(saved)", "Maybe::Some(41)"), "E0405");
        }

        #[test]
        fn while_let_temporary_finishes_before_retesting_and_on_early_return() {
            let code = format!(
                "{SLOT}{}",
                r#"
                fn main() i64 {
                    let a = [Slot::new(20), Slot::new(21)];
                    let cursor = a.iter();
                    while let item := cursor.next() {
                        item.bump();
                        if item.n == 22 { return item.n + 20; }
                    }
                    return 0;
                }
            "#
            );
            execute(&code, b"");
            reject(
                &code.replace("item.bump();", "let more = cursor.next(); item.bump();"),
                "E0402",
            );
            reject(&code.replace("return 0;", "return item.n + 0;"), "E0201");
        }

        #[test]
        fn while_let_restitutes_on_continue_break_and_exhaustion() {
            let program = r#"
                fn main() i64 {
                    let a = [Slot::new(19), Slot::new(19)];
                    {
                        let cursor = a.iter();
                        let first = true;
                        while let item := cursor.next() {
                            item.bump();
                            if first { first = false; continue; }
                            break;
                        }
                    }
                    {
                        let cursor = a.iter();
                        while let item = cursor.next() { item.bump(); }
                    }
                    return a[0].n + a[1].n;
                }
            "#;
            let with_cleanup = SLOT.replace(
                "fn bump",
                "fn clean(self) { unchecked { @c++ { std::putchar(67); } } } fn bump",
            );
            execute(&format!("{with_cleanup}{program}"), b"CC");
        }

        #[test]
        fn let_conditions_check_the_selected_payload_origin_and_permissions() {
            for keyword in ["if", "while"] {
                let main = format!(
                    "fn main() {{ let s = Slot::new(1); {keyword} let y := get(s,true) {{ y.bump(); }} }}"
                );
                let program = format!("{SLOT}{MAYBE_SLOT}{main}");
                for (before, after, code) in [
                    (
                        "return Maybe::None;",
                        "return Maybe::Some(Slot::new(9));",
                        "E0405",
                    ),
                    ("get(s,true)", "get(Slot::new(1),true)", "E0405"),
                    ("get(s,true)", "Maybe::Some(Slot::new(1))", "E0405"),
                    ("x: Slot", "x: read Slot", "E0501"),
                    (":=", "+=", "E0102"),
                ] {
                    reject(&program.replace(before, after), code);
                }
                reject(
                    &format!("{program} fn eat(x: retain Slot) {{}}")
                        .replace("y.bump();", "eat(y);"),
                    "E0404",
                );
            }
        }

        #[test]
        fn arrays_have_no_next_and_cursor_acquisitions_cannot_be_bypassed() {
            reject("fn main(){let a=[1,2];let x=a.next();}", "E0303");
            reject(
                "fn main(){let a=[1,2];let x=a.iter(2);}",
                "array iter() takes no arguments",
            );
            reject(
                "use std::babi;async fn read_all() {let a=[20,22];for x in a{yield;}}fn main(){let job=babi::spawn(read_all());job.join();}",
                "E0309",
            );
            for (body, code) in [
                ("for x in a { a[0].n += 1; }", "E0402"),
                ("for x in a { consume(x); }", "E0404"),
                (
                    "let c=a.iter();if let x=c.next(){let other=c.next();x.bump();}",
                    "E0402",
                ),
            ] {
                reject(
                    &format!(
                        "{SLOT} fn consume(x:retain Slot){{}} fn main(){{let a=[Slot::new(1);2];{body}}}"
                    ),
                    code,
                );
            }
            reject(
                &format!("{SLOT} fn bad(a:read [Slot;2]){{for x in a{{x.bump();}}}} fn main(){{}}"),
                "E0501",
            );
            reject(
                "use std::array::ArrayIter; fn bad() ArrayIter<[i64;2],i64>{let a=[1,2];return a.iter();}fn main(){}",
                "E0403",
            );
        }
    }

    #[test]
    fn nested_scoped_target_exists_only_on_the_selected_payload() {
        let declarations = r#"
            use std::{Handle,Result,Option};

            #(datastack:region_size=4K)
            struct Counter {
                n: i64;
                new() { self.n = 40; }
                pub fn increment(self) { self.n += 1; }
            }

            struct Holder {
                counter: Handle<Counter>;
                new(counter: retain Handle<Counter>)
                from counter { self.counter = counter; }
                pub fn use_counter(self) { self.counter.increment(); }
            }

            fn choose(mode: read i64, counter: retain Handle<Counter>) Result<Option<Holder>,i64>
            from counter {
                if mode == 0 { return Result::Ok(Option::None); }
                if mode == 1 { return Result::Err(1); }
                return Result::Ok(Option::Some(Holder::new(counter)));
            }
        "#;
        let main = r#"
            fn main() i64 {
                let c = Counter::new();
                match choose(0,Handle::new(c)) {
                    Result::Ok(Option::None) => {},
                    _ => { return 1; }
                }
                match choose(1,Handle::new(c)) {
                    Result::Err(1) => {},
                    _ => { return 2; }
                }
                match choose(2,Handle::new(c)) {
                    Result::Ok(Option::Some(held)) => { held.use_counter(); },
                    _ => { return 3; }
                }
                c.increment();
                let n = c.n;
                return n;
            }
        "#;
        execute(&format!("{declarations}{main}"), &[]);
        let conflict = main.replace("held.use_counter();", "c.increment();");
        reject(&format!("{declarations}{conflict}"), "E0402");
        let escape = r#"
            fn leak() Result<Option<Holder>,i64> {
                let c = Counter::new();
                return choose(2,Handle::new(c));
            }
            fn main() { let x = leak(); }
        "#;
        reject(&format!("{declarations}{escape}"), "E0403");
    }

    #[test]
    fn buffered_stream_restitutes_after_nested_retention_and_cleans_once() {
        execute(include_str!("../stdlib/tests/handle.crb"), &[42]);
    }

    #[test]
    fn both_explicit_forms_forwarding_and_repeated_receivers_use_the_same_target() {
        execute(
            r#"
            use std::Handle;
            struct File {
                n:i64;
                new() { self.n=36; }
                pub fn bump(self) { self.n+=1; }
            }
            fn get(h:Handle<File>,calls:i64) Handle<File>
            from h { calls+=1; return h; }

            fn recurse(h:Handle<File>,i:i64) {
                if i>0 { h.bump(); recurse(h,i-1); }
            }

            fn work(file:File) {
                let h=Handle::new(file);
                let calls=0;
                get(h,calls).bump();
                if calls!=1 { return; }
                h.deref().bump();
                { let y:=*h; y.bump(); }
                recurse(h,2);
                return;
            }

            fn main() i64 {
                let file=File::new();
                work(file);
                file.bump();
                let result=file.n;
                return result;
            }
        "#,
            &[],
        );
    }

    #[test]
    fn scalar_copy_and_address_round_trip() {
        execute(
            r#"
            use std::Handle;
            fn main() i64 {
                let n=40;
                unchecked {
                    const address: Address<i64> = addrof(n);
                    let p = address;
                    let item:=valueof<i64>(p);
                    item+=1;
                }
                {
                    let h=Handle::new(n);
                    let copied=*(h);
                    {let y:=*h; y+=1;}
                    if copied!=41 {return 1;}
                }
                return n;
            }
        "#,
            &[],
        );
    }

    #[test]
    fn cancellation_of_a_lazy_future_restitutes_the_target() {
        execute(
            r#"
            use std::Handle;
            struct File { n:i64; new(){self.n=42;} pub fn bump(self){self.n+=1;} }
            async fn work(h:retain Handle<File>){yield;h.bump();}
            fn main()i64 {
                let file=File::new();
                {let h=Handle::new(file);let future=work(h);}
                let n=file.n;
                return n;
            }
        "#,
            &[],
        );
    }

    #[test]
    fn exclusive_positions_are_restored_only_when_the_active_holder_ends() {
        let prelude = "use std::Handle; struct F{new(){}pub fn b(self){}} fn take(x:retain F){}";
        for (body, reason) in [
            ("let h=Handle::new(F::new());", "E0405"),
            ("let h=Handle::new(f);let k=Handle::new(f);", "E0402"),
            ("let h=Handle::new(f);let y:=*h;h.b();", "E0402"),
            ("let h=Handle::new(f);take(*h);", "E0404"),
            ("let h=Handle::new(f);f.b();", "E0402"),
        ] {
            reject(
                &format!("{prelude}fn main(){{let f=F::new();{body}}}"),
                reason,
            );
        }
        reject(
            "use std::Handle;struct F{new(){}}fn give(x:send Handle<F>){}fn main(){let f=F::new();let h=Handle::new(f);give(h);}",
            "requires send",
        );
        reject(
            "use std::Handle;struct F{n:i64;new(){self.n=0;}pub fn b(self){self.n+=1;}}fn change(h:read Handle<F>){h.b();}fn main(){let f=F::new();let h=Handle::new(f);change(h);}",
            "E0501",
        );
    }

    #[test]
    fn caller_scope_is_part_of_the_result_contract() {
        execute(
            r#"
            use std::Handle;
            struct Token: read scope !send { n:i64; new(){self.n=40;} }
            enum Status: scope { Ready, Waiting }
            fn make() scope Token {return Token::new();}
            fn status() scope Status {return Status::Ready;}
            fn wrap(n:i64) scope Handle<i64>
            from n {return Handle::new(n);}
            fn main()i64 {
                let factory=make;
                let token=factory();
                let n=1;
                {let a=wrap(n);let v:=*a;v+=1;}
                match status() {
                    Status::Ready=>{return token.n+n;},
                    Status::Waiting=>{return 0;}
                }
            }
            "#,
            &[],
        );
    }

    #[test]
    fn caller_scope_preserves_an_exact_field_receipt() {
        execute(
            r#"
            use std::Handle;
            struct Data {
                n:i64;
                new(){self.n=41;}
                fn get(self) scope Handle<i64>
                from self.n {return Handle::new(self.n);}
            }
            fn main()i64 {
                let data=Data::new();
                {let h=data.get();let y:=*h;y+=1;}
                let n=data.n;
                return n;
            }
            "#,
            &[],
        );
    }

    #[test]
    fn caller_scope_reaches_direct_retained_constructors_and_factories() {
        let source = include_str!("../docs/reproducers/std-string-split/factory.crb");
        execute(source, &[]);

        let direct = "return Parts::new(Handle<[u8]>::new(self.bytes));";
        reject(
            &source.replace(
                direct,
                "let h=Handle<[u8]>::new(self.bytes); return Parts::new(h);",
            ),
            "E0403",
        );
        reject(
            &source.replace(
                direct,
                "let local=Data::new(); return Parts::new(Handle<[u8]>::new(local.bytes));",
            ),
            "E0408",
        );
        let other = source.replace(direct, "return Parts::new(wrap(self.bytes));")
            + "fn wrap(v:read [u8]) scope Handle<[u8]> from v{return Handle<[u8]>::new(v);}";
        execute(&other, &[]);
        reject(&source.replace(") scope Parts", ") Parts"), "E0403");
        reject(
            &source.replace("if first[0]", "first[0]=1; if first[0]"),
            "E0501",
        );
    }

    #[test]
    fn caller_scope_follows_multiple_retained_fields_and_preserves_writes() {
        execute(
            r#"
            use std::Handle;
            struct Middle: scope {
                h: Handle<i64>;
                new(h: retain Handle<i64>) from h { self.h = h; }
            }
            struct Outer: scope {
                m: Middle;
                new(m: retain Middle) from m { self.m = m; }
            }
            fn wrap(n:i64) scope Outer
            from n {
                return Outer::new(Middle::new(Handle::new(n)));
            }
            fn main()i64 {
                let n = 40;
                {
                    let result = wrap(n);
                    let value := *result.m.h;
                    value += 2;
                }
                return n;
            }
            "#,
            &[],
        );
    }

    #[test]
    fn direct_scoped_returns_use_the_first_receiving_scope() {
        for marker in ["", ":scope"] {
            let header = format!(
                "struct Ticket{marker}{{n:i64;new(){{self.n=42;}}}}
                 fn make()scope Ticket{{return Ticket::new();}}
                 fn forward()scope Ticket{{return make();}}
                 async fn fetch()scope Ticket{{yield;return forward();}}
                 async fn relay()scope Ticket{{return fetch().await;}}
                 async fn take()scope Ticket{{return relay().await;}}"
            );
            execute(
                &format!(
                    "use std::babi; {header}async fn application()i64{{let t=take().await;let n=t.n;return n;}}fn main()i64{{let task=babi::spawn(application());return task.join();}}"
                ),
                &[],
            );
            for body in [
                "fn fail()scope Ticket{let t=forward();return t;}fn main(){let x=fail();}",
                "async fn fail()scope Ticket{let t=fetch().await;return t;}fn main(){let x=fail();}",
                "fn main(){let x=make();{x=forward();}}",
            ] {
                reject(&format!("{header}{body}"), "E0403");
            }
        }
    }

    #[test]
    fn scoped_results_keep_receiver_limits_without_masking() {
        let header = "
            struct Ticket{new(){}}
            struct Owner{
                new(){}
                fn ticket(self)scope Ticket{return Ticket::new();}
                fn answer(self)i64{return 42;}
            }
            fn relay(o:Owner)scope Ticket{return o.ticket();}
            fn pass(o:Owner)scope Ticket{return relay(o);}
        ";
        execute(
            &format!("{header}fn main()i64{{let o=Owner::new();let t=pass(o);return o.answer();}}"),
            &[],
        );
        for body in [
            "fn fail()scope Ticket{let o=Owner::new();return o.ticket();}fn main(){let t=fail();}",
            "fn fail()scope Ticket{let o=Owner::new();return pass(o);}fn main(){let t=fail();}",
            "fn main(){let t=Owner::new().ticket();}",
            "fn main(){let o=Owner::new();let t=o.ticket();o=Owner::new();}",
            "fn main(){let o=Owner::new();let t=pass(o);o=Owner::new();}",
        ] {
            reject(&format!("{header}{body}"), "E0403");
        }
    }

    #[test]
    fn blocking_mutex_protects_the_original_across_peers_and_workers() {
        execute(include_str!("../stdlib/tests/sync.crb"), &[]);
        execute(
            r#"
            use std::thread;
            use std::sync::{MutexState, Mutex};
            struct Data {
                n: i64;
                new() { self.n = 40; }
                fn verify(self) {
                    unchecked {
                        const p = addrof(self);
                        @c++(includes={"cstdio"}) {
                            static const void* original = ${p};
                            if (original != ${p}) putchar(33);
                        }
                    }
                }
                fn bump(self) { self.n += 1; }
                fn clean(self) { unchecked { @c++(includes={"cstdio"}) { putchar(68); } } }
            }
            fn worker(peer: retain Mutex<Data>) i64 {
                let guard = peer.lock();
                guard.verify();
                guard.bump();
                return 0;
            }
            fn main() i64 {
                let data = Data::new();
                data.verify();
                {
                    let state = MutexState<Data>::new(data);
                    let mutex = state.mutex();
                    let peer = mutex.clone();
                    let status = thread::run_with(worker, peer);
                    let guard = mutex.lock();
                    guard.verify();
                    guard.bump();
                }
                data.verify();
                return data.n + 0;
            }
        "#,
            b"D",
        );
        reject(
            include_str!("../stdlib/tests/negative/sync_guard_escape.crb"),
            "E0403",
        );
        reject(
            include_str!("../stdlib/tests/negative/raw_guard.crb"),
            "E0204",
        );
    }

    #[test]
    fn mutex_preserves_nested_inline_and_region_storage() {
        execute(
            r#"
            use std::sync::MutexState;
            use std::Vector;

            #(datastack:region_size=1K)
            struct Slot {
                n: i64;
                new() { self.n = 40; }
            }
            struct Dispatcher {
                buffer: [Slot; 16];
                new() { self.buffer = [Slot::new(); 16]; }
                fn update(self) { self.buffer[3].n += 2; }
            }
            fn main() i64 {
                let data = Dispatcher::new();
                {
                    let state = MutexState<Dispatcher>::new(data);
                    let a = state.mutex();
                    let peer = a.clone();
                    let guard = peer.lock();
                    guard.update();
                }
                let values = Vector<i64>::new();
                {
                    let state = MutexState<Vector<i64>>::new(values);
                    let a = state.mutex();
                    let guard = a.lock();
                    let items := guard.deref();
                    items.push(data.buffer[3].n);
                }
                return values.index(0) + 0;
            }
        "#,
            &[],
        );
    }

    #[test]
    fn mutex_target_and_descriptor_exclusivity() {
        let header = r#"
            use std::sync::{MutexState, MutexGuard, Mutex};
            fn retire(peer: retain Mutex<i64>) {}
            fn finish(g: retain MutexGuard<i64>) {}
            #(type:T) fn cross(value: send T) {}
            fn main() {
                let value = 42;
                let state = MutexState<i64>::new(value);
                let mutex = state.mutex();
                let peer = mutex.clone();
                let guard = peer.lock();
        "#;
        for body in [
            "value = 0;",
            "retire(mutex); let other = state.mutex();",
            "let other = state.mutex();",
            "let n := guard.deref(); let other := guard.deref();",
            "let n := guard.deref(); finish(guard); n = 0;",
        ] {
            reject(&format!("{header}{body}}}"), "E0402");
        }
        reject(&format!("{header}cross(guard);}}"), "E0309");
        reject(
            "fn main() { let n = 1; unchecked { const p = unsafe_addrof(n); } }",
            "reserved for the standard library",
        );
    }

    #[test]
    fn mutex_reports_one_failure_per_non_send_argument() {
        for module in ["std::sync", "std::sync::asyn"] {
            let code = r#"
                use MODULE::MutexState;
                struct Local: !send { new() {} }
                struct Container {
                    inner: Local;
                    new() { self.inner = Local::new(); }
                }
                fn main() {
                    let data = Container::new();
                    let state = MutexState<Container>::new(data);
                }
            "#
            .replace("MODULE", module);
            let (_, output) = compile(&code, false);
            let message = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success());
            assert_eq!(message.matches("error[E0309]").count(), 1, "{message}");
            assert!(
                message.contains("MutexState<Container>::new(data)"),
                "{message}"
            );
        }
    }

    #[test]
    fn async_mutex_guard_can_be_received_but_cannot_outlive_a_local_mutex() {
        execute(include_str!("../stdlib/tests/async_sync.crb"), &[]);
        execute(
            r#"
            use std::babi;
            use std::sync::asyn::MutexState;
            async fn locked() i64 {
                let value = 41;
                let state = MutexState<i64>::new(value);
                let mutex = state.mutex();
                {
                    let guard = mutex.lock().await;
                    yield;
                    let item := guard.deref();
                    item = 42;
                }
                let again = mutex.lock().await;
                return again.deref() + 0;
            }

            fn main() i64 { let task=babi::spawn(locked()); return task.join(); }
            "#,
            &[],
        );
        reject(
            include_str!("../stdlib/tests/negative/async_sync_guard_escape.crb"),
            "E0403",
        );
        reject(
            include_str!("../stdlib/tests/negative/async_sync_receiver_escape.crb"),
            "E0403",
        );
    }

    #[test]
    fn caller_scope_does_not_promote_existing_limits_or_local_targets() {
        let header = "struct X:scope{new(){}}fn make()scope X{return X::new();}";
        for body in [
            "fn fail()X{return make();}fn main(){let x=fail();}",
            "fn fail()scope X{let x=X::new();return x;}fn main(){let x=fail();}",
            "fn fail()scope X{let x=make();return x;}fn main(){let x=fail();}",
            "fn main(){let x=X::new();{x=make();}}",
        ] {
            reject(&format!("{header}{body}"), "E0403");
        }
        reject("struct X:scoped{new(){}}fn main(){}", "syntax");
        reject(
            "struct X{new(){}}fn make()scope X{return X::new();}fn fail()X{return make();}fn main(){let x=fail();}",
            "E0403",
        );
        reject(
            "struct X:scope{new(){}}async fn make()scope X{yield;return X::new();}async fn fail()X{return make().await;}fn main(){let future=fail();}",
            "E0403",
        );
        reject(
            "use std::Handle;fn wrap()scope Handle<i64>{let n=1;return Handle::new(n);}fn main(){let h=wrap();}",
            "E0411",
        );
    }

    #[test]
    fn allocation_owns_its_slot_until_cleanup_and_cannot_escape_or_alias() {
        let prelude = "use std::collections::Pool;use std::collections;#(datastack:region_size=1K)";
        for (body, reason) in [
            ("let a=p.get(0);let b=p.get(0);", "E0406"),
            ("let a=p.get(0);p.clear();", "E0402"),
            ("let a=collections::A<i64>::new(3);", "private"),
        ] {
            reject(
                &format!("{prelude}fn main(){{let p=Pool<i64>::new();p.insert(1);{body}}}"),
                reason,
            );
        }
        reject(
            &format!(
                "{prelude}fn leak(p:Pool<i64>)collections::A<i64> from p{{return p.get(0);}}fn main(){{let p=Pool<i64>::new();p.insert(1);let a=leak(p);}}"
            ),
            "E0403",
        );
    }

    #[test]
    fn pool_reacquisition_preserves_the_original_item() {
        execute(
            r#"
            use std::collections::Pool;
            #(datastack:region_size=1K)
            fn main()i64 {
                let p=Pool<i64>::new();
                p.insert(41);
                {let a=p.get(0);let item:=*a;item+=1;}
                if p.len()!=1 {return 1;}
                let b=p.get(0);
                let n=*b;
                return n;
            }
            "#,
            &[],
        );
    }

    #[test]
    fn activation_limits_apply_to_holders_and_assignments() {
        let prelude = "struct X:scope{new(){}} struct R{x:X;new(x:retain X) from x{self.x=x;}}";
        for invalid in [
            "fn fail()X{return X::new();}fn main(){let x=fail();}",
            "fn fail()R{return R::new(X::new());}fn main(){let x=fail();}",
            "fn fail()(X,i64){return (X::new(),1);}fn main(){let t=fail();}",
            "enum E:scope{A,B}fn fail()E{return E::A;}fn main(){let e=fail();}",
            "fn main(){let x=X::new();{x=X::new();}}",
            "fn mutate(r:R){r.x=X::new();}fn main(){let r=R::new(X::new());mutate(r);}",
        ] {
            reject(&format!("{prelude}{invalid}"), "E0403");
        }
        let (_, result) = compile(
            &format!(
                "{prelude}fn forward(x:retain X)X from x{{return x;}}fn main(){{let x=X::new();let y=forward(x);}}"
            ),
            false,
        );
        success(result);
    }

    #[test]
    fn raw_addresses_mask_immediately_even_when_unused_or_moved() {
        for body in [
            "const a = addrof(value); const b = addrof(value);",
            "let a = addrof(value); value += 1;",
            "const a = addrof(value); let b = a; let c = addrof(value);",
        ] {
            reject(
                &format!("fn main() {{ let value=42; unchecked {{ {body} }} }}"),
                "E0402",
            );
        }

        execute(
            r#"
            struct Data { a:i64; b:i64; new(){self.a=39;self.b=1;} }
            fn main() i64 {
                let d=Data::new();
                unchecked {
                    const p=addrof(d.a);
                    const q=addrof(d.b);
                    let x:=valueof<i64>(p);
                    let y:=valueof<i64>(q);
                    x+=1;
                    y+=1;
                }
                return d.a+d.b;
            }
        "#,
            &[],
        );
    }

    #[test]
    fn retained_fields_preserve_exact_bindings_and_direct_methods_win() {
        execute(
            r#"
            struct File {
                n:i64;
                new() {self.n=40;}
                pub fn score(self)i64 {let n=self.n;return n;}
                pub fn bump(self){self.n+=1;}
            }
            struct Wrapper: !send {
                p:Address<File>;
                new(value:File) from value {unchecked{self.p=addrof(value);}}
                pub fn deref(self) File from self {unchecked{return valueof<File>(self.p);}}
                fn score(self)i64 {return 1;}
            }
            struct Reader {
                h:Wrapper;
                new(h:retain Wrapper) from h {self.h=h;}
            }
            fn main()i64 {
                let file=File::new();
                let reader=Reader::new(Wrapper::new(file));
                reader.h.bump();
                return reader.h.score()+(*reader.h).score();
            }
        "#,
            &[],
        );
    }

    #[test]
    fn same_scope_replacement_restores_each_target_before_cleanup() {
        execute(
            r#"
            use std::Handle;
            struct File {
                n:i64;
                new(){self.n=41;}
                pub fn bump(self){self.n+=1;}
                fn clean(self) {
                    unchecked {
                        const p = addrof(self.n);
                        @c++(includes={"stdio.h","stdint.h"}) {
                            putchar(*static_cast<int64_t*>(${p}));
                        }
                    }
                }
            }
            fn main()i64 {
                let a=File::new();
                let h=Handle::new(a);
                let b=File::new();
                h=Handle::new(b);
                h.bump();
                a.bump();
                return 42;
            }
        "#,
            b"**",
        );
    }

    #[test]
    fn scoped_address_checks_apply_before_native_emission() {
        reject(
            r#"
            struct Cell {
                p:Address<i64>;
                new(n:i64) from n {unchecked{self.p=addrof(n);}}
            }
            fn bad(n:i64) Cell from n {return Cell::new(n);}
            fn main(){let x=42;let p=bad(x);}
        "#,
            "E0403",
        );
        reject(
            "fn main(){let x=42;const p=addrof(x);}",
            "enclosing unchecked",
        );
        reject(
            "fn bad(value:i64) Address<i64> from value {unchecked{return addrof(value);}}fn main(){let x=1;unchecked{let p=bad(x);}}",
            "E0403",
        );
        reject(
            "fn bad(x:read i64){unchecked{let p=addrof(x);let m:=valueof<i64>(p);m+=1;}}fn main(){let x=42;bad(x);}",
            "E0501",
        );
        reject(
            "fn main(){let x=42;unchecked{let p=addrof(x);let m:=valueof<i64>(p);let z:=valueof<i64>(p);}}",
            "E0402",
        );
        reject(
            r#"
            use std::Handle;
            struct File {new(){}}
            struct Reader {
                h:Handle<File>;
                new(h:retain Handle<File>) from h {self.h=h;}
            }
            fn send_it(x:send Reader){}
            fn main(){let f=File::new();let h=Handle::new(f);let r=Reader::new(h);send_it(r);}
        "#,
            "requires send",
        );
    }

    #[test]
    fn primitive_sequence_methods_use_the_same_forwarded_receiver() {
        execute(
            r#"
            use std::Handle;
            #(datastack:region_size=4K)
            struct Data { bytes:[u8]; new(){} }
            fn main()i64 {
                let d=Data::new();
                {
                    let h=Handle::new(d.bytes);
                    h.push(42);
                    if h.len()!=1 {return 1;}
                    let view=h.range(0,1);
                    if view[0]!=42 {return 3;}
                }
                if d.bytes[0]!=42 {return 2;}
                return 42;
            }
        "#,
            &[],
        );
    }

    #[test]
    fn nested_receivers_follow_each_binding_and_cycles_end_at_resolution() {
        execute(
            r#"
            use std::Handle;
            struct File {
                n:i64;
                new(){self.n=40;}
                pub fn bump(self){self.n+=1;}
            }
            fn bump(h:Handle<Handle<File>>){h.bump();}
            fn main()i64 {
                let f=File::new();
                {
                    let h=Handle::new(f);
                    {let h2=Handle::new(h);bump(h2);}
                    h.bump();
                }
                let r=f.n;
                return r;
            }
        "#,
            &[],
        );
        reject(
            r#"
            struct Cycle:scope {
                p:Address<Cycle>;
                new(x:Cycle) from x{unchecked{self.p=addrof(x);}}
                fn deref(self) Cycle from self{unchecked{return valueof<Cycle>(self.p);}}
            }
            fn probe(x:Cycle){x.absent();}
            fn main(){}
        "#,
            "cyclic dereference",
        );
    }

    #[test]
    fn address_provenance_and_protocol_are_checked() {
        for (source, reason) in [
            (
                "fn main(){let x:i64=1;unchecked{let p=addrof(x);let m=valueof<bool>(p);}}",
                "expected bool, found i64",
            ),
            (
                "fn main(){let x=1;unchecked{let p=addrof(x);p=addrof(x);}}",
                "E0502",
            ),
            (
                "struct H:scope{a:Address<i64>;new(n:i64,m:i64) from n{unchecked{self.a=addrof(m);}}}fn main(){let a=1;let b=2;let h=H::new(a,b);}",
                "E0411",
            ),
            (
                "struct F{new(){}fn deref(self)i64{return 1;}}fn main(){let f=F::new();let x=*f;}",
                "expected deref",
            ),
            (
                "struct H:scope{a:Address<i64>;new(x:i64) from x{unchecked{self.a=addrof(x);}}fn deref(self)i64 from self{return 1;}}fn main(){let n=1;let h=H::new(n);let x=*h;}",
                "E0411",
            ),
        ] {
            reject(source, reason);
        }
    }
}

#[test]
fn native_vector_shares_the_live_descriptor_and_cleans_local_storage() {
    let t = Temp::new();
    t.write("main.crb", include_str!("support/native_vector.crb"));
    success(
        t.command()
            .env(
                "CORBO_STDLIB_DIR",
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src"),
            )
            .args(["build", "main.crb", "-o", "native_vector"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        Command::new(t.0.join("native_vector"))
            .status()
            .unwrap()
            .code(),
        Some(42)
    );
}

#[test]
fn native_scope_preserves_copied_string_in_older_vector() {
    let t = Temp::new();
    t.write("main.crb", include_str!("support/native_scope.crb"));
    success(
        t.command()
            .env(
                "CORBO_STDLIB_DIR",
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src"),
            )
            .args(["build", "main.crb", "-o", "native_scope"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        Command::new(t.0.join("native_scope"))
            .status()
            .unwrap()
            .code(),
        Some(42)
    );
}

#[test]
fn installed_storage_provider_constructs_in_a_loop() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write("vector.crb", include_str!("../stdlib/tests/vector.crb"));
    success(
        t.command()
            .env("CORBO_STDLIB_DIR", &stdlib)
            .args(["build", "vector.crb", "-o", "vector"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        Command::new(t.0.join("vector")).status().unwrap().code(),
        Some(42)
    );
}

#[test]
fn storage_provider_preserves_the_element_constructors_module_visibility() {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write("demo/package.toml", "[package]\nname='demo'\n");
    t.write("demo/src/model/item.crb", "pub struct Item{new(x:i64){}}");
    for method in ["new", "push"] {
        t.write("demo/src/main.crb",&format!("use std::Vector;use demo::model::Item;#(datastack:region_size=1K)fn main(){{let v=Vector<Item>::new();v.{method}(42);}}"));
        let out = t
            .command()
            .env("CORBO_STDLIB_DIR", &stdlib)
            .args(["check", "demo"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("E0304"),
            "{out:?}"
        );
    }
    t.write(
        "demo/src/model/item.crb",
        "pub struct Item{pub new(x:i64){}}",
    );
    success(
        t.command()
            .env("CORBO_STDLIB_DIR", &stdlib)
            .args(["check", "demo"])
            .output()
            .unwrap(),
    );
}

mod primitive_extensions {
    use super::*;

    const BLOCK: &str = r#"
        extend u16 | u32 {
            fn hidden(self: read) bool { return self == 0; }
            pub fn zero() Self { return 0; }
        }
        extend u16 | u32 {
            pub fn check(self: read) bool { return self.hidden(); }

            #(type:T)
            pub fn ignore(self: read, value: read T) bool { return self.check(); }
        }
    "#;

    fn reject(t: &Temp, source: &str, expected: &str) {
        t.write("main.crb", source);
        let output = t.run(&["check", "main.crb", "--stdlib-dir", "library"]);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && error.contains(expected),
            "{source}\n{error}"
        );
    }

    #[test]
    fn grouped_methods_are_ordinary_native_calls_without_imports() {
        let t = Temp::new();
        t.write("library/primitives/numbers.crb", BLOCK);
        t.write(
            "main.crb",
            r#"
            fn main() i64 {
                let v = u16::zero();
                let w = u32::zero();
                if !v.check() { return 1; }
                if !w.ignore<i64>(3) { return 2; }
                return 42;
            }
        "#,
        );
        success(t.run(&[
            "build",
            "main.crb",
            "--stdlib-dir",
            "library",
            "-o",
            "client",
        ]));
        let result = Command::new(t.0.join("client")).output().unwrap();
        assert_eq!(result.status.code(), Some(42), "{result:?}");
    }

    #[test]
    fn namespaces_preserve_visibility_and_reject_ordinary_package_extensions() {
        let t = Temp::new();
        t.write("library/primitives/numbers.crb", BLOCK);
        reject(&t, "extend i8 { pub fn f(self) {} }", "only std");
        reject(&t, "fn main(){let x:u16=0; x.hidden();}", "E0304");
        reject(&t, "fn main(){let x:u16=0; x.eq(x);}", "E0303");
        reject(
            &t,
            "fn main(){let x:u16=0; let y:u32=0; x.ignore<u16>(y);}",
            "expected u16, found u32",
        );
        t.write(
            "library/primitives/other/file.crb",
            "extend u16 {fn hidden(self) {}}",
        );
        reject(&t, "fn main(){}", "duplicate declaration");
    }

    #[test]
    fn only_methods_can_extend_builtins_and_all_target_bodies_are_checked() {
        let t = Temp::new();
        for (block, message) in [
            ("extend Thing {fn check(self){}}", "(syntax)"),
            ("extend i64 {value:i64;}", "(syntax)"),
            ("extend i64 {new(){}}", "(syntax)"),
            ("extend i64 {fn clean(self){}}", "invalid primitive method"),
            (
                "extend i64 {system fn offset(self)usize{return 0;}}",
                "invalid primitive method",
            ),
            ("extend i64 {fn SIZE()usize{return 1;}}", "(syntax)"),
            (
                "extend i64 | bool {fn sum(self) Self {return self+1;}}",
                "E0301",
            ),
        ] {
            t.write("library/primitives/block.crb", block);
            reject(&t, "fn main(){}", message);
        }
    }
}

#[path = "packages/cmake.rs"]
mod cmake;

#[test]
fn import_diagnostics_distinguish_private_aliases_from_missing_names() {
    let t = Temp::new();
    t.write(
        "library/sync/lock.crb",
        "#(type:T is i64 | u64) pub struct Mutex{value:T;}",
    );
    t.write("library/sync/asyn/lock.crb", "use std::sync::Mutex;");
    t.write(
        "library/result.crb",
        "#(type:T) #(type:E) pub enum Result{Ok(T), Err(E)}",
    );
    t.write("main.crb", "use std::sync::asyn::Mutex;\nstruct Settings{pub const FRAME_SIZE:usize=4;}\nfn f(m:Mutex<i64>) Result<usize,i64>{return Ok(FRAME_SIZE);}");
    let report = t.run(&[
        "check",
        "main.crb",
        "--stdlib-dir",
        "library",
        "--error-format",
        "json",
    ]);
    let errors: serde_json::Value = serde_json::from_slice(&report.stderr).unwrap();
    assert_eq!(errors.as_array().unwrap().len(), 3, "{errors}");
    let private = &errors[0];
    assert_eq!(private["code"], "E0204");
    assert!(
        private["message"]
            .as_str()
            .unwrap()
            .contains("imports `Mutex` privately")
    );
    assert!(
        private["suggestions"][0]["message"]
            .as_str()
            .unwrap()
            .contains("use std::sync::Mutex;")
    );
    for label in [
        "public declaration here",
        "allowed types for `T`",
        "`Mutex` needed here",
    ] {
        assert!(
            private["secondary"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["message"] == label),
            "{private}"
        );
    }
    assert_eq!(
        errors[1]["suggestions"][0]["edits"][0]["replacement"],
        "use std::Result;\n"
    );
    assert_eq!(
        errors[2]["suggestions"][0]["edits"][0]["replacement"],
        "Settings::FRAME_SIZE"
    );
}

#[test]
fn missing_import_edit_is_usable_without_loading_unrelated_modules() {
    let t = Temp::new();
    t.write("library/sync/lock.crb", "pub struct Mutex{}");
    t.write("library/unrelated/a.crb", "invalid syntax");
    let source = "fn f(m:Mutex){}\r\n";
    t.write("main.crb", source);
    let args = [
        "check",
        "main.crb",
        "--stdlib-dir",
        "library",
        "--error-format",
        "json",
    ];
    let result = t.run(&args);
    let errors: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
    let suggestion = &errors[0]["suggestions"][0];
    assert_eq!(suggestion["applicability"], "review");
    let edit = &suggestion["edits"][0];
    assert_eq!(edit["location"]["start"], 0);
    assert_eq!(edit["location"]["end"], 0);
    assert_eq!(edit["replacement"], "use std::sync::Mutex;\r\n");
    t.write(
        "main.crb",
        &format!("{}{source}", edit["replacement"].as_str().unwrap()),
    );
    success(t.run(&args));
}

#[cfg(target_os = "macos")]
#[path = "packages/sdk.rs"]
mod sdk;

#[path = "packages/incremental.rs"]
mod incremental;

#[cfg(unix)]
#[path = "packages/parallel.rs"]
mod parallel;

#[test]
fn wrong_std_import_replaces_the_path_and_groups_uses() {
    let t = Temp::new();
    let library = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    let args = ["check", "main.crb", "--error-format", "json"];
    for (wrong, right, name) in [
        ("std::Mutex", "std::sync::Mutex", "Mutex"),
        ("std::collections::Vector", "std::Vector", "Vector"),
    ] {
        let source = format!("use {wrong};\nfn f(a:{name}<i64>, b:{name}<i64>){{}}");
        t.write("main.crb", &source);
        let check = || {
            t.command()
                .env("CORBO_STDLIB_DIR", &library)
                .args(args)
                .output()
                .unwrap()
        };
        let result = check();
        assert!(!result.status.success());
        let errors: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
        assert_eq!(errors.as_array().unwrap().len(), 1, "{errors}");
        let report = &errors[0];
        assert_eq!(report["code"], "E0203");
        assert_eq!(report["secondary"].as_array().unwrap().len(), 2);
        let suggestion = &report["suggestions"][0];
        assert_eq!(suggestion["applicability"], "review");
        let edit = &suggestion["edits"][0];
        assert_eq!(edit["replacement"], right);
        let start = edit["location"]["start"].as_u64().unwrap() as usize;
        let end = edit["location"]["end"].as_u64().unwrap() as usize;
        assert_eq!(&source[start..end], wrong);
        let mut corrected = source;
        corrected.replace_range(start..end, edit["replacement"].as_str().unwrap());
        t.write("main.crb", &corrected);
        success(check());
    }
}

mod lifecycle {
    use super::*;

    const WRITER: &str = r#"
        pub struct Writer {
            pub new() {}

            pub fn flush(self): required {
                unchecked { @c++(includes={"stdio.h"}) { printf("F"); } }
            }

            pub fn write(self) {
                unchecked { @c++(includes={"stdio.h"}) { printf("W"); } }
            }

            pub fn cancel(self): drops {
                unchecked { @c++(includes={"stdio.h"}) { printf("X"); } }
            }

            fn clean(self) {
                unchecked { @c++(includes={"stdio.h"}) { printf("C"); } }
            }
        }
    "#;

    fn client(library: &str, body: &str) -> Temp {
        let t = Temp::new();
        t.write("library/resources/resource.crb", library);
        t.write(
            "library/babi/launch.crb",
            include_str!("../stdlib/src/babi/launch.crb"),
        );
        t.write("main.crb", &format!("use std::resources::Writer; {body}"));
        t
    }

    fn trace(library: &str, body: &str, expected: &[u8]) {
        let t = client(library, body);
        success(t.run(&["build", "main.crb", "--stdlib-dir", "library", "-o", "out"]));
        let result = Command::new(t.0.join("out")).output().unwrap();
        assert_eq!(result.status.code(), Some(42), "{result:?}");
        assert_eq!(result.stdout, expected, "{result:?}");
    }

    #[test]
    fn required_follows_a_move_and_only_runs_on_the_outstanding_branch() {
        trace(
            WRITER,
            "
            fn run(flag: read bool) {
                let w=Writer::new();
                if flag { w.flush(); }
                let moved=w;
                moved.write();
            }
            fn main() i64 {
                run(true);
                run(false);
                let first=Writer::new();
                first.flush();
                first.cancel();
                let second=Writer::new();
                second.cancel();
                return 42;
            }
        ",
            b"FWCWFCFXCXFC",
        );
    }

    #[test]
    fn completion_follows_actual_function_exits_and_parameter_restitution() {
        trace(
            WRITER,
            "
            fn pass(w: Writer, flag: read bool) {
                if flag { w.flush(); }
            }
            fn finish(w: retain Writer) { w.write(); }
            fn make(flag: read bool) Writer {
                let w=Writer::new();
                if flag {w.flush();}
                return w;
            }
            fn use_it(first: read bool, second: read bool) {
                let item=make(first);
                pass(item,second);
                finish(item);
            }
            fn main() i64 {
                use_it(true,false);
                use_it(false,true);
                use_it(false,false);
                use_it(true,true);
                return 42;
            }
        ",
            b"FWCFWCWFCFFWC",
        );
    }

    #[test]
    fn completion_returns_through_a_temporary_future_capture() {
        trace(
            WRITER,
            "
            use std::babi;
            async fn flush(w: Writer) { yield; w.flush(); }
            async fn worker() {
                let w=Writer::new();
                flush(w).await;
                w.write();
            }
            async fn application() i64 {
                let w=Writer::new();
                flush(w).await;
                worker().await;
                return 42;
            }
            fn main() i64 {let task=babi::spawn(application());return task.join();}
        ",
            b"FFWCC",
        );
    }

    #[test]
    fn async_drops_consumes_at_creation_and_preserves_completion_through_cancellation() {
        let library = WRITER.replace(
            "pub fn write",
            "
            pub async fn run(self): drops {
                yield;
                self.write();
            }
            pub fn write",
        );
        trace(
            &library,
            "
            use std::babi;
            async fn application() i64 {
                { let w=Writer::new(); let task=w.run(); }
                { let w=Writer::new(); w.flush(); let task=w.run(); }
                { let w=Writer::new(); w.run().await; }
                return 42;
            }
            fn main() i64 {let task=babi::spawn(application());return task.join();}
        ",
            b"FCFCWFC",
        );
        reject(
            &client(
                &library,
                "
            fn main(){let w=Writer::new();let task=w.run();w.write();}
        ",
            ),
            "moved value",
        );
    }

    #[test]
    fn implicit_operation_without_a_user_clean_and_through_a_field() {
        let library = &WRITER[..WRITER.find("fn clean").unwrap()];
        trace(
            &format!("{library} }}"),
            "
            struct Outer {
                w: Writer;
                new() {self.w=Writer::new();}
            }
            fn main() i64 {
                { let wrapper=Outer::new(); }
                { let item=Writer::new(); item.flush(); item.write(); }
                return 42;
            }
        ",
            b"FFW",
        );
    }

    #[test]
    fn replacement_and_early_exits_end_separate_lifetimes() {
        trace(
            WRITER,
            "
            fn run(flag: read bool) {
                let w=Writer::new();
                w.flush();
                if flag { return; }
                w=Writer::new();
                w.write();
            }
            fn main() i64 {
                run(true);
                run(false);
                let a=Writer::new();
                let b=Writer::new();
                return 42;
            }
        ",
            b"FCFCWFCFCFC",
        );
    }

    #[test]
    fn implicit_consuming_call_discards_err_before_receiver_cleanup() {
        trace(
            r#"
            pub struct Error {
                new() {}
                fn clean(self) {
                    unchecked { @c++(includes={"stdio.h"}) { printf("E"); } }
                }
            }

            pub enum Outcome { Ok, #(?) Err(Error) }

            pub struct Writer {
                pub new() {}
                pub fn join(self) Outcome: drops required {
                    unchecked { @c++(includes={"stdio.h"}) { printf("J"); } }
                    return Outcome::Err(Error::new());
                }
                pub fn cancel(self): drops {
                    unchecked { @c++(includes={"stdio.h"}) { printf("X"); } }
                }
                fn clean(self) {
                    unchecked { @c++(includes={"stdio.h"}) { printf("C"); } }
                }
            }
        "#,
            "
            fn main() i64 {
                { let a=Writer::new(); }
                { let b=Writer::new(); b.cancel(); }
                { let c=Writer::new(); let result=c.join(); }
                return 42;
            }
        ",
            b"JECXJECJCE",
        );
    }

    fn reject(t: &Temp, expected: &str) {
        let out = t.run(&["check", "main.crb", "--stdlib-dir", "library"]);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && error.contains(expected), "{error}");
    }

    #[test]
    fn explicit_arguments_are_mandatory_on_each_destroying_path() {
        let library = WRITER.replace("flush(self)", "close(self, force: read bool)");
        reject(
            &client(
                &library,
                "
            fn run(flag: bool) {
                let w=Writer::new();
                if flag { w.close(true); }
            }
            fn main(){run(false);}
        ",
            ),
            "close(force)",
        );
        trace(
            &library,
            "fn main() i64 {
            let w=Writer::new(); w.close(false); w.write(); return 42;
        }",
            b"FWC",
        );
    }

    #[test]
    fn required_call_through_bound_method_and_loop_remains_explicit() {
        trace(
            WRITER,
            "
            fn main() i64 {
                {
                    let w=Writer::new();
                    let flush=w.flush;
                    flush();
                }
                let w=Writer::new();
                let i=0;
                while i<2 {w.flush();i+=1;}
                return 42;
            }
        ",
            b"FCFFC",
        );
    }

    #[test]
    fn required_arguments_follow_actual_storage_across_helpers_and_replacement() {
        let library = WRITER.replace("flush(self)", "close(self, force: read bool)");
        trace(
            &library,
            "
            fn close_it(item: Writer) { item.close(true); }
            fn finish(item: retain Writer) { item.write(); }
            fn main() i64 {
                let w=Writer::new();
                close_it(w);
                let moved=w;
                finish(moved);
                return 42;
            }
        ",
            b"FWC",
        );
        for body in [
            "fn main(){let w=Writer::new();w.close(true);w=Writer::new();}",
            "fn main(){let w=Writer::new();w.cancel();}",
            "fn main(){let x=Writer::new(); let y=Writer::new(); x.close(true);}",
            "fn eat(w:retain Writer){} fn main(){let w=Writer::new();eat(w);}",
        ] {
            reject(&client(&library, body), "close(force)");
        }
    }

    #[test]
    fn generic_required_receivers_and_temporary_restitution() {
        trace(
            &format!("#(type:T) {WRITER}"),
            "
            fn main() i64 {
                let w=Writer<i64>::new();
                { let temp:=w; temp.flush(); }
                w.write();
                { let other=Writer<bool>::new(); }
                return 42;
            }
        ",
            b"FWFCC",
        );
    }

    #[test]
    fn method_properties_reject_invalid_contracts_and_use_after_drop() {
        let body = "fn main(){let w=Writer::new();}";
        for (replacement, reason) in [
            ("async fn flush(self): required", "must be synchronous"),
            (
                "fn flush(self): required {} fn again(self): required",
                "only one required",
            ),
            ("fn flush(): drops", "self receiver"),
        ] {
            reject(
                &client(
                    &WRITER.replace("fn flush(self): required", replacement),
                    body,
                ),
                reason,
            );
        }
        reject(
            &client(
                WRITER,
                "fn main(){let w=Writer::new(); w.cancel(); w.write();}",
            ),
            "this `drops` method consumes its receiver",
        );
        let t = Temp::new();
        t.write("library/resources/resource.crb", WRITER);
        t.write(
            "main.crb",
            "struct User { fn wait(self): required {} } fn main() {}",
        );
        reject(&t, "only std");
    }
}

fn run_enum_conditions(source: &str) {
    let t = Temp::new();
    let stdlib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src");
    t.write("package.toml", "[package]\nname='app'");
    t.write("src/main.crb", source);
    success(
        t.command()
            .env("CORBO_STDLIB_DIR", stdlib)
            .args(["build", ".", "-o", "conditions"])
            .output()
            .unwrap(),
    );
    assert_eq!(
        Command::new(t.0.join("conditions"))
            .status()
            .unwrap()
            .code(),
        Some(42)
    );
}

#[test]
fn std_conditions_match_nested_tags_before_guards_and_evaluate_loop_sources_once() {
    run_enum_conditions(
        r#"
use std::{Option,Result};
fn count(n:i64) bool { n+=1; return true; }
fn score(e:Option<Result<i64,i64>>, n:i64) i64 {
    if e is Some(Ok(x)); count(n) && x>10 { return x+0; }
    return 0;
}
fn step(n:i64) Option<i64> {
    n+=1;
    return None if n>3;
    return Some(n+0);
}
fn main() i64 {
    let n=0;
    let a:Option<Result<i64,i64>>=Some(Ok(41));
    let b:Option<Result<i64,i64>>=Some(Err(10));
    let c:Option<Result<i64,i64>>=None;
    let r=score(a,n)+score(b,n)+score(c,n);
    let i=0;
    let sum=0;
    while step(i) is Some(v); v<3 { sum+=v; }
    guarantee(i==3 && sum==3);
    return r+n;
}
"#,
    );
}

#[test]
fn std_conditions_suspend_during_a_guard_and_resume_before_mutable_access() {
    run_enum_conditions(
        r#"
use std::babi;
enum E { X(i64), Y }
async fn enabled(v: read i64) bool {
    yield if v > 1;
    return v > 0;
}
async fn bump(v: i64) { v += 2; }
async fn run() i64 {
    let e = E::X(40);
    if e is E::X(v); enabled(v).await {
        bump(v).await if v == 40;
    }
    if e is E::X(v) { return v + 0; }
    return 1;
}
fn main() i64 { let task = babi::spawn(run()); return task.join(); }
"#,
    );
}

mod extern_bindings {
    use super::*;

    #[test]
    fn rejects_invalid_export_contracts_at_the_responsible_stage() {
        let t = Temp::new();
        for (src, expected) in [
            ("extern fn secret(){}", "must be public"),
            ("extern pub async fn wait(){}", "must be synchronous"),
            (
                "struct Worker { extern pub async fn wait(self){} }",
                "must be synchronous",
            ),
            ("extern pub fn number() i64 {return 1;}", "StaticAddress<T>"),
            (
                "extern pub fn f(v:i64) Address<i64> {unchecked{return addrof(v);}}",
                "needs a from clause",
            ),
            (
                "extern pub fn f(v:i64) Address<i64> from v {let local=1; unchecked{return addrof(local);}}",
                "E0411",
            ),
            (
                "extern pub fn f(a:i64,b:i64) Address<i64> from a {unchecked{return addrof(b);}}",
                "E0407",
            ),
            (
                "extern pub fn f(a:i64) Address<i64> from a {unchecked{const p=addrof(a);return p;}}",
                "E0403",
            ),
            (
                "extern pub fn f(a:i64) Address<i64> from a {unchecked{return addrof(a);}} fn main(){let n=1;unchecked{let p=f(n); n=2;}}",
                "E0402",
            ),
            (
                "struct Local: !send {} extern pub fn f(a:Local){}",
                "non-send",
            ),
            ("extern pub fn f(a:retain i64){}", "temporarily"),
            ("#(type:T) extern pub fn f(a:T){}", "concrete"),
        ] {
            t.write("bridge.crb", src);
            let output = t.run(&["check", "bridge.crb"]);
            let message = String::from_utf8_lossy(&output.stderr);
            assert!(
                !output.status.success() && message.contains(expected),
                "{src}\n{message}"
            );
        }
        t.write("bridge.crb", "pub fn not_exported(){}");
        let o = t.run(&["build", "--lib", "bridge.crb"]);
        assert!(!o.status.success());
        assert!(String::from_utf8_lossy(&o.stderr).contains("extern pub fn"));
        assert!(!t.0.join("build/libbridge.a").exists());
    }

    fn host(t: &Temp, source: &str) -> PathBuf {
        t.write("host.cpp", source);
        let executable = t.0.join(format!("host{}", std::env::consts::EXE_SUFFIX));
        let mut cxx = Command::new(std::env::var_os("CXX").unwrap_or("c++".into()));
        cxx.current_dir(&t.0)
            .args([
                "-std=c++17",
                "-pthread",
                "-Ibuild/include",
                "host.cpp",
                "build/libbridge.a",
                "-o",
            ])
            .arg(&executable);
        if cfg!(windows) {
            cxx.args(["-lws2_32", "-lbcrypt", "-ladvapi32"]);
        }
        success(cxx.output().unwrap());
        executable
    }

    #[test]
    fn package_archive_calls_an_exported_method_with_a_cmake_dependency() {
        let t = Temp::new();
        t.write(
            "package.toml",
            "[package]\nname='bridge'\n[dependencies]\nkit={path='kit',build='cmake'}",
        );
        t.write(
            "kit/CMakeLists.txt",
            r#"cmake_minimum_required(VERSION 3.21)
project(kit LANGUAGES CXX)
add_library(kit INTERFACE)
target_include_directories(kit INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}")"#,
        );
        t.write("kit/increment.hpp", "inline int increment_by(){return 1;}");
        t.write(
            "src/main.crb",
            r#"
pub struct Envelope {
    key: StaticAddress<i64>;
    extern pub fn take(self) StaticAddress<i64> from self {
        unchecked { return self.key; }
    }
}
pub struct Counter {
    count:i64;
    extern pub fn increment(self) {
        let delta:i64=0;
        unchecked { @c++(includes={"increment.hpp"}) { ${delta}=increment_by(); } }
        self.count+=delta;
    }
    extern pub fn inspect(self:read) Address<i64> from self.count {
        unchecked { return addrof(self.count); }
    }
}
"#,
        );
        success(t.run(&["build", "--lib", "."]));
        let executable = host(
            &t,
            r#"
#include "bridge.hpp"
#include <cassert>
int main() {
    corbo::runtime.boot();
    CorboAddress root{};
    auto* home=corbo_static_reserve(corbo::runtime.stack(),8,8,0,&root);
    corbo::detail::ScalarLayout<int64_t>::construct({home,root},41);
    const auto key=corbo_static_publish({home,root},nullptr,0);
    const auto n=corbo::StaticAddress<bridge::Counter>::load(&key);
    bridge::Counter::increment(n);
    assert(bridge::Counter::inspect(n).load()==42);
    assert(corbo::free(n));

    // The returned identity must survive release of the containing descriptor.
    const auto x=corbo::runtime.allocate<int64_t>(57);
    auto* packet_home=corbo_static_reserve(corbo::runtime.stack(),sizeof x,8,0,&root);
    std::memcpy(corbo_address_access(packet_home,root,0,sizeof x,8), &x, sizeof x);
    const auto packet_key=corbo_static_publish({packet_home,root},nullptr,0);
    const auto packet=corbo::StaticAddress<bridge::Envelope>::load(&packet_key);
    const auto result=bridge::Envelope::take(packet);
    assert(corbo::free(packet));
    assert(corbo::resolve(result).stack==corbo::resolve(x).stack);
    assert(corbo::free(result));
    assert(!corbo::free(x));
    corbo::runtime.shutdown();
}
"#,
        );
        success(Command::new(executable).current_dir(&t.0).output().unwrap());
    }

    #[test]
    fn into_static_preserves_the_original_target_and_finalizes_only_at_free() {
        let t = Temp::new();
        t.write(
            "bridge.crb",
            r#"
use std::WeakHandler;

pub struct Item {
    value: i64;

    pub new(n: i64) {
        self.value = n;
    }

    extern pub fn view(self: read) Address<i64> from self.value {
        unchecked { return addrof(self.value); }
    }

    fn clean(self) {
        unchecked {
            let p = addrof(self.value);
            @c++(includes={"stdio.h"}) {
                putchar(*static_cast<int64_t*>(${p}));
            }
        }
    }
}

extern pub fn create() StaticAddress<Item> {
    let h = WeakHandler<Item>::new(65);
    unchecked {
        const p = addrof(h);
        @c++(includes={"stdio.h"}) {
            struct Item;
            const auto key = corbo::StaticAddress<Item>::load(${p});
            const auto b = corbo::resolve(key);
            printf("%p ", corbo_address_pointer(b.stack, b.address, 0, 8, 8));
        }
    }
    unchecked { return h.into_static(); }
}

extern pub fn number() StaticAddress<i64> {
    let h = WeakHandler<i64>::new(41);
    if let value := *h {
        value += 1;
    }
    unchecked { return h.into_static(); }
}
"#);
        let built = t.command()
            .args(["build", "--lib", "bridge.crb", "--stdlib-dir"])
            .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("stdlib/src"))
            .output().unwrap();
        success(built);
        let executable = host(&t, r#"
#include "bridge.hpp"
#include <cassert>
#include <cstdio>

int main() {
    corbo::runtime.boot();
    const auto number = bridge::number();
    const auto binding = corbo::resolve(number);
    int64_t n;
    std::memcpy(&n, corbo_address_read(binding.stack, binding.address, 0, 8, 8), sizeof n);
    assert(n == 42);
    assert(corbo::free(number));
    const auto item = bridge::create();
    assert(bridge::Item::view(item).load() == 65);
    std::printf("%p X", bridge::Item::view(item).data());
    assert(corbo::free(item));
    assert(!corbo::free(item));
    assert(!corbo::resolve(item).stack);
    const auto second = bridge::create();
    assert(!corbo::resolve(item).stack);
    assert(!corbo::free(item));
    assert(bridge::Item::view(second).load() == 65);
    std::printf("%p Y", bridge::Item::view(second).data());
    assert(corbo::free(second));
    corbo::runtime.shutdown();
}
"#);
        let output = Command::new(executable).current_dir(&t.0).output().unwrap();
        let trace = String::from_utf8(output.stdout.clone()).unwrap();
        success(output);
        // Each construction prints its target before handoff. Compare it to
        // the exported view, then observe one clean ('A') at each free.
        let (first, rest) = trace.split_once(" XA").expect(&trace);
        let second = rest.strip_suffix(" YA").expect(&trace);
        for pair in [first, second] {
            let (before, after) = pair.split_once(' ').expect(&trace);
            assert_eq!(before, after, "{trace}");
        }
    }

    #[test]
    fn cpp_host_uses_static_arguments_and_original_bounded_result() {
        let t = Temp::new();
        t.write(
            "bridge.crb",
            r#"
pub fn hidden(n:i64) { n += 1; }
extern pub fn increment(n:i64) { hidden(n); }
extern pub fn inspect(n:read i64) Address<i64> from n {
    unchecked { return addrof(n); }
}
extern pub fn select(flag:read bool, a:i64, b:i64) Address<i64> from a | b {
    if flag { unchecked { return addrof(a); } }
    unchecked { return addrof(b); }
}

fn main() i64 { return 73; }
"#,
        );
        success(t.run(&["build", "--lib", "bridge.crb", "--dump-stages", "stages"]));
        let header = std::fs::read_to_string(t.0.join("build/include/bridge.hpp")).unwrap();
        assert!(!header.contains("hidden") && !header.contains("main"));
        let executable = host(
            &t,
            r#"
#include "bridge.hpp"
#include <cassert>
#include <type_traits>
int main(int argc,char**) {
    using Key=corbo::StaticAddress<int64_t>;
    using View=corbo::Address<int64_t>;
    static_assert(!std::is_assignable_v<Key&,Key>);
    static_assert(!std::is_assignable_v<View&,View>);
    static_assert(!std::is_invocable_v<decltype(bridge::increment),int64_t>);
    static_assert(!std::is_invocable_v<decltype(bridge::increment),View>);
    static_assert(!std::is_invocable_v<decltype(bridge::increment),corbo::StaticAddress<bool>>);
    corbo::runtime.boot();
    auto& rt=corbo::runtime;
    const auto x=rt.allocate<int64_t>(41);
    const auto y=rt.allocate<int64_t>(7);
    const auto yes=rt.allocate<bool>(true);
    const auto no=rt.allocate<bool>(false);
    const auto before=corbo_stack_info(rt.stack());
    bridge::increment(x);
    for(int i=0;i<1000;++i){
        assert(bridge::inspect(x).load()==42);
        assert(bridge::select(yes,x,y).load()==42);
        assert(bridge::select(no,x,y).load()==7);
    }
    const auto storage=corbo::resolve(x);
    assert(bridge::inspect(x).data()==corbo_address_read(storage.stack,storage.address,0,8,8));
    assert(corbo_stack_info(rt.stack()).cursor==before.cursor);
    assert(corbo::free(x) && !corbo::free(x));
    const auto fresh=rt.allocate<int64_t>(88);
    if(argc>1) bridge::increment(x);
    assert(bridge::inspect(fresh).load()==88);
    assert(corbo::free(fresh) && corbo::free(y) && corbo::free(yes) && corbo::free(no));
    rt.shutdown();
}
"#,
        );
        success(
            Command::new(&executable)
                .current_dir(&t.0)
                .output()
                .unwrap(),
        );
        let stale = Command::new(executable)
            .current_dir(&t.0)
            .arg("stale")
            .output()
            .unwrap();
        assert!(!stale.status.success());
        assert!(String::from_utf8_lossy(&stale.stderr).contains("expired extern input"));
    }
}
