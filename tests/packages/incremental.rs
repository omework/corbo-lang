//! Inspect artifacts and timing spans without executing the generated program.
use super::{Temp, success, timing_stages};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

fn objects(dir: &Path) -> BTreeMap<PathBuf, SystemTime> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(objects(&path));
        } else if path
            .extension()
            .is_some_and(|ext| ext == "o" || ext == "obj" || ext == "a" || ext == "lib")
        {
            found.insert(path.clone(), path.metadata().unwrap().modified().unwrap());
        }
    }
    found
}

#[test]
fn cmake_edits_rebuild_only_the_application_and_preserve_the_last_good_binary() {
    let t = Temp::new();
    t.write(
        "app/package.toml",
        "[package]\nname='app'\n[dependencies]\nkit={path='../kit',targets=['kit']}",
    );
    t.write(
        "kit/CMakeLists.txt",
        r#"cmake_minimum_required(VERSION 3.21)
project(Kit LANGUAGES CXX)
add_library(kit STATIC kit.cpp)
set_target_properties(kit PROPERTIES ARCHIVE_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/out")
target_include_directories(kit PUBLIC .)"#,
    );
    t.write("kit/kit.cpp", "int offset(){return 10;}");
    t.write(
        "kit/kit.hpp",
        r#"#ifdef __EXCEPTIONS
#error generated code lost -fno-exceptions
#endif
int offset();"#,
    );
    let source = r#"fn main()i64{
        let n:i64=0;
        unchecked { @c++(includes={"kit.hpp"}) { ${n}=offset()+31; } }
        return n;
    }"#;
    let build = |text: &str| {
        t.write("app/src/main.crb", text);
        t.run(&["build", "app"])
    };
    success(build(source));
    let binary =
        t.0.join(format!("app/build/app{}", std::env::consts::EXE_SUFFIX));
    let initial = fs::read(&binary).unwrap();
    let cache = t.0.join("app/build/.corbo-cmake");
    let stable = || {
        objects(&cache)
            .into_iter()
            .filter(|(p, _)| {
                let name = p.file_name().unwrap().to_string_lossy();
                [
                    "platform.cpp",
                    "memory.cpp",
                    "async.cpp",
                    "boot.cpp",
                    "kit.cpp",
                    "libkit.a",
                    "kit.lib",
                ]
                .iter()
                .any(|needle| name.contains(needle))
            })
            .collect::<BTreeMap<_, _>>()
    };
    let original = stable();
    assert!(original.len() >= 5, "{original:?}");
    let changed = source.replace("+31", "+32");
    success(build(&changed));
    let second = fs::read(&binary).unwrap();
    assert_ne!(initial, second);
    assert_eq!(original, stable());

    let broken = build(&source.replace("offset()", "missing_function()"));
    assert!(!broken.status.success());
    assert!(String::from_utf8_lossy(&broken.stderr).contains("missing_function"));
    assert_eq!(fs::read(&binary).unwrap(), second);
    success(build(source));
    assert_ne!(fs::read(&binary).unwrap(), second);
    assert_eq!(original, stable());
}

#[test]
fn direct_build_reuses_runtime_repairs_one_damaged_entry_and_separates_profiles() {
    let t = Temp::new();
    let build = |value: i64, profile: &str| {
        t.write("main.crb", &format!("fn main()i64{{return {value};}}"));
        let output = t
            .command()
            .env("CORBO_TIMINGS", "1")
            .args(["build", "main.crb", "--profile", profile])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stages = timing_stages(&output.stderr);
        assert!(stages.iter().any(|s| s == "native.program"));
        assert!(stages.iter().any(|s| s == "native.link"));
        stages
            .into_iter()
            .filter(|s| s.starts_with("native.runtime.") && s != "native.runtime.lookup")
            .collect::<Vec<_>>()
    };
    assert!(build(40, "release").len() >= 3);
    assert!(build(41, "release").is_empty());
    let root = t.0.join("cache/native-runtime-v1");
    let dir = fs::read_dir(&root).unwrap().next().unwrap().unwrap().path();
    let entry = dir.join("memory");
    let mut bytes = fs::read(&entry).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&entry, bytes).unwrap();
    assert_eq!(build(42, "release"), ["native.runtime.memory"]);
    assert!(build(43, "release").is_empty());
    assert!(build(44, "debug").len() >= 3);
    assert!(build(45, "release").is_empty());
}
