//! Build-only tests. Control the installed SDKs and linker response without
//! depending on a particular version of the developer tools on the host.
use super::{Temp, success};
use std::{fs, os::unix::fs::PermissionsExt};

fn fixture() -> Temp {
    let t = Temp::new();
    t.write(
        "app/package.toml",
        "[package]\nname='app'\n[dependencies]\nlib={path='../lib'}",
    );
    t.write("app/src/main.crb", "fn main(){}");
    t.write("direct.crb", "fn main(){}");
    t.write("lib/CMakeLists.txt", "add_library(lib INTERFACE)");
    for sdk in ["MacOSX", "MacOSX3", "MacOSX2", "MacOSX1"] {
        t.write(&format!("{sdk}.sdk/version"), sdk);
    }
    t.write("bin/xcrun", "#!/bin/sh\necho \"$ROOT/MacOSX.sdk\"\n");
    t.write(
        "bin/cmake",
        r#"#!/bin/sh
if [ "$1" = --build ]; then
    mkdir -p "$2/out/Release"
    echo linked > "$2/out/Release/program"
    exit 0
fi
sdk=default
for arg in "$@"; do
    case "$arg" in -DCMAKE_OSX_SYSROOT=*) sdk=${arg##*/} ;; esac
done
echo "$sdk" >> "$ROOT/attempts"
if [ "$sdk" = "$FAIL_ON" ]; then echo "source error" >&2; exit 1; fi
if [ "$sdk" != "$WORKS" ]; then echo "tapi: unknown architecture" >&2; exit 1; fi
"#,
    );
    t.write(
        "bin/c++",
        r#"#!/bin/sh
if [ "$1" = --version ]; then echo "clang $VERSION"; exit 0; fi
sdk=default
while [ $# -gt 0 ]; do
    case "$1" in
        -o) shift; out=$1 ;;
        -isysroot) shift; sdk=${1##*/} ;;
    esac
    shift
done
echo "$sdk" >> "$ROOT/attempts"
if [ "$sdk" != "$WORKS" ]; then echo "tapi: unknown architecture" >&2; exit 1; fi
echo compiled > "$out"
"#,
    );
    for command in ["xcrun", "cmake", "c++"] {
        fs::set_permissions(
            t.0.join("bin").join(command),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    t
}

fn build(t: &Temp, input: &str, works: &str, env: &[(&str, &str)], expected: &[&str]) {
    t.write("attempts", "");
    let output = t
        .command()
        .env("ROOT", &t.0)
        .env("PATH", format!("{}/bin:/usr/bin:/bin", t.0.display()))
        .env("CXX", "c++")
        .env_remove("SDKROOT")
        .env_remove("CMAKE_TOOLCHAIN_FILE")
        .env("WORKS", works)
        .env("FAIL_ON", "")
        .env("VERSION", "1")
        .envs(env.iter().copied())
        .args(["build", input, "--jobs", "2"])
        .output()
        .unwrap();
    if env.iter().any(|(key, _)| *key == "FAIL_ON") {
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("source error"));
    } else {
        success(output);
    }
    let attempts = fs::read_to_string(t.0.join("attempts")).unwrap();
    assert_eq!(attempts.lines().collect::<Vec<_>>(), expected);
}

const THREE: &str = "MacOSX3.sdk";
const TWO: &str = "MacOSX2.sdk";
const ONE: &str = "MacOSX1.sdk";

#[test]
fn caches_only_successful_sdk_and_recovers_from_a_stale_choice() {
    let t = fixture();
    build(&t, "app", TWO, &[], &["default", THREE, TWO]);
    t.write("app/src/main.crb", "fn main()i64{return 1;}");
    build(&t, "app", TWO, &[], &[TWO]);
    build(&t, "app", ONE, &[("FAIL_ON", TWO)], &[TWO]);
    build(&t, "app", ONE, &[], &[TWO, "default", THREE, ONE]);
    build(&t, "app", ONE, &[], &[ONE]);
    fs::rename(t.0.join(ONE), t.0.join("removed")).unwrap();
    build(&t, "app", TWO, &[], &["default", THREE, TWO]);
    build(&t, "app", TWO, &[], &[TWO]);
}

#[test]
fn macos_sdk_selection_respects_overrides_and_build_context() {
    let t = fixture();
    build(&t, "app", TWO, &[("FAIL_ON", THREE)], &["default", THREE]);
    build(&t, "app", TWO, &[], &["default", THREE, TWO]);
    build(
        &t,
        "app",
        "default",
        &[("SDKROOT", "explicit")],
        &["default"],
    );
    build(
        &t,
        "app",
        "default",
        &[("CMAKE_TOOLCHAIN_FILE", "lib/CMakeLists.txt")],
        &["default"],
    );
    build(&t, "app", THREE, &[("VERSION", "2")], &["default", THREE]);
    build(&t, "app", TWO, &[], &[TWO]);
    // A failed parallel batch must drain before the SDK retry. The successful
    // batch and its linker must then agree on -isysroot.
    build(
        &t,
        "direct.crb",
        THREE,
        &[],
        &[
            "default", "default", "default", "default", THREE, THREE, THREE, THREE, THREE,
        ],
    );
    // The warm build compiles the program and links cached runtime objects.
    build(&t, "direct.crb", THREE, &[], &[THREE; 2]);
    build(&t, "app", TWO, &[], &[TWO]);
}

#[test]
fn macos_sdk_cache_is_optional_and_cannot_supply_an_arbitrary_path() {
    let t = fixture();
    build(&t, "app", "default", &[], &["default"]);
    let hints = t.0.join("cache/macos-sdk-v1");
    assert!(!hints.exists());
    build(&t, "app", TWO, &[], &["default", THREE, TWO]);
    let file = fs::read_dir(&hints)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(&file, "/outside/MacOSX.sdk").unwrap();
    build(&t, "app", THREE, &[], &["default", THREE]);
    build(&t, "app", THREE, &[], &[THREE]);
    // A directory in place of the hint makes both reads and replacement fail.
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    build(&t, "app", TWO, &[], &["default", THREE, TWO]);
}
