//! The same CLI builds a Corbo entry or a package that wraps a CMake library.
use super::{Command, Temp, success};
use std::fs;

fn manifest(t: &Temp, deps: &str) {
    t.write(
        "app/package.toml",
        &format!("[package]\nname='app'\n[dependencies]\n{deps}"),
    );
}

fn run(t: &Temp, code: i32) {
    let binary =
        t.0.join(format!("app/build/app{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(Command::new(binary).status().unwrap().code(), Some(code));
}

fn failure(t: &Temp, expected: &str) {
    let out = t.run(&["build", "app"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains(expected),
        "expected {expected}: {stderr}"
    );
}

#[test]
fn selects_configured_targets_and_preserves_usage_requirements_and_output() {
    let t = Temp::new();
    let project = include_str!("../../examples/cmake/awesome-math/CMakeLists.txt");
    t.write(
        "awesome-math/CMakeLists.txt",
        &format!(
            r#"{project}
add_library(Math::Geo ALIAS geometry)
add_executable(tool bad.cpp)
add_library(unrelated STATIC bad.cpp)
add_library(settings INTERFACE)
target_compile_definitions(geometry PUBLIC WIDTH=6)
target_compile_options(settings INTERFACE -DHEIGHT=7)
"#
        ),
    );
    t.write("awesome-math/bad.cpp", "#error unselected target built");
    t.write(
        "awesome-math/arithmetic.cpp",
        include_str!("../../examples/cmake/awesome-math/arithmetic.cpp"),
    );
    t.write(
        "awesome-math/geometry.cpp",
        include_str!("../../examples/cmake/awesome-math/geometry.cpp"),
    );
    t.write(
        "awesome-math/include/geometry/rectangle.hpp",
        include_str!("../../examples/cmake/awesome-math/include/geometry/rectangle.hpp"),
    );
    // Only the generated consumer gets both libraries' public requirements.
    let main = include_str!("../../examples/cmake/calculator/src/main.crb");
    t.write("app/src/main.crb", &main.replace("${result} =", "#if WIDTH != 6 || HEIGHT != 7\n#error missing public requirements\n#endif\n            ${result} ="));
    manifest(&t, "math={path='../awesome-math'}");
    success(t.run(&["check", "app"]));
    success(t.run(&["emit-cpp", "app"]));
    assert!(!t.0.join("app/build").exists());
    failure(&t, "multiple library targets");
    for invalid in ["missing", "tool", "corbo_program"] {
        manifest(
            &t,
            &format!("math={{path='../awesome-math',targets=['{invalid}']}}"),
        );
        failure(&t, "not a consumable target");
    }
    manifest(
        &t,
        "math={path='../awesome-math',targets=['Math::Geo','settings']}",
    );
    success(t.run(&["build", "app"]));
    run(&t, 42);
    assert!(!t.0.join("awesome-math/CMakeCache.txt").exists());
    t.write("awesome-math/geometry.cpp", "#error deliberately broken");
    failure(&t, "deliberately broken");
    run(&t, 42);
}

#[test]
fn auto_selects_nested_header_only_target_and_keeps_cmake_out_of_frontend() {
    let t = Temp::new();
    t.write(
        "app/src/main.crb",
        r#"fn main() i64 {
        let n:i64=0;
        unchecked { @c++(includes={"answer.hpp"}) { ${n} = answer(); } }
        return n;
    }"#,
    );
    t.write("lib dir/package.toml", "bad Corbo manifest");
    t.write(
        "lib dir/CMakeLists.txt",
        r#"cmake_minimum_required(VERSION 3.21)
project(Native LANGUAGES CXX)
file(WRITE "${CMAKE_BINARY_DIR}/configured" "yes")
add_subdirectory(inner)
add_executable(other skipped.cpp)"#,
    );
    t.write("lib dir/skipped.cpp", "#error executable is not a library");
    t.write(
        "lib dir/inner/CMakeLists.txt",
        r#"add_library(headers INTERFACE)
add_library(Public::Headers ALIAS headers)
target_include_directories(headers INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}")
target_compile_definitions(headers INTERFACE ANSWER=${VALUE})"#,
    );
    t.write(
        "lib dir/inner/answer.hpp",
        "inline int answer(){return ANSWER+0;}",
    );
    let configure = |n| {
        manifest(
            &t,
            &format!("kit={{path='../lib dir',build='cmake',cmake={{VALUE='{n}'}}}}"),
        )
    };
    configure(42);
    success(t.run(&["check", "app"]));
    success(t.run(&["emit-cpp", "app"]));
    assert!(!t.0.join("app/build").exists());
    let build = || success(t.run(&["build", "app/src/main.crb", "--profile", "debug"]));
    build();
    run(&t, 42);
    let cache = t.0.join("app/build/.corbo-cmake");
    let dirs = || {
        fs::read_dir(&cache)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>()
    };
    let generated = dirs()
        .into_iter()
        .map(|dir| {
            dir.join("build/out/Debug")
                .join(format!("program{}", std::env::consts::EXE_SUFFIX))
        })
        .find(|p| p.is_file())
        .unwrap();
    let mtime = || fs::metadata(&generated).unwrap().modified().unwrap();
    let first = mtime();
    build();
    assert_eq!(first, mtime(), "unchanged native executable relinked");
    // Force the stale-build case even on filesystems with fine-grained clocks.
    let header = t.0.join("lib dir/inner/answer.hpp");
    let timestamp = fs::metadata(&header).unwrap().modified().unwrap();
    t.write(
        "lib dir/inner/answer.hpp",
        "inline int answer(){return ANSWER+1;}",
    );
    fs::File::options()
        .write(true)
        .open(header)
        .unwrap()
        .set_modified(timestamp)
        .unwrap();
    build();
    run(&t, 43);
    let count = dirs().len();
    configure(20);
    build();
    run(&t, 21);
    assert!(dirs().len() > count);
}

#[test]
fn pinned_git_c_library_in_a_corbo_wrapper_respects_subdir_and_revision() {
    let t = Temp::new();
    manifest(&t, "wrapper={path='../wrapper'}");
    t.write(
        "app/src/main.crb",
        "use wrapper::value;fn main()i64{return value();}",
    );
    t.write(
        "wrapper/src/lib.crb",
        r#"pub fn value() i64 {
        let n:i64=0;
        unchecked { @c++(includes={"answer.h"}) { ${n}=answer(); } }
        return n;
    }"#,
    );
    t.write(
        "repo/native/CMakeLists.txt",
        r#"cmake_minimum_required(VERSION 3.21)
project(Answer LANGUAGES C)
add_library(c_answer STATIC answer.c)
target_include_directories(c_answer PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")"#,
    );
    t.write("repo/native/answer.h", "extern \"C\" int answer(void);");
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(t.0.join("repo"))
            .args([
                "-c",
                "user.name=Jabar",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "--quiet"]);
    for code in [41, 42] {
        t.write(
            "repo/native/answer.c",
            &format!("int answer(void){{return {code};}}"),
        );
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "fixture"]);
        let rev = git(&["rev-parse", "HEAD"]);
        t.write("wrapper/package.toml",&format!("[package]\nname='wrapper'\n[dependencies]\nkit={{git='../repo',rev='{rev}',subdir='native'}}"));
        success(t.run(&["build", "app"]));
        run(&t, code);
        // Rechecking a pinned tree rejects even ignored build products.
        success(t.run(&["check", "app"]));
    }
}

#[test]
fn executable_only_and_cross_project_target_requests_are_diagnosed() {
    let t = Temp::new();
    t.write("app/src/main.crb", "fn main(){}");
    t.write(
        "a/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.21)\nproject(A)\nadd_library(first INTERFACE)",
    );
    t.write(
        "b/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.21)\nproject(B)\nadd_executable(tool tool.cpp)",
    );
    t.write("b/tool.cpp", "int main(){}");
    manifest(&t, "a={path='../a'}\nb={path='../b'}");
    failure(&t, "no consumable library targets");
    t.write(
        "b/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.21)\nproject(B)\nadd_library(second INTERFACE)",
    );
    manifest(&t, "a={path='../a'}\nb={path='../b',targets=['first']}");
    failure(&t, "not a consumable target");
}

#[cfg(unix)]
#[test]
fn shared_library_runs_from_the_published_executable_location() {
    let t = Temp::new();
    manifest(&t, "dep={path='../dep'}");
    t.write("dep/CMakeLists.txt","cmake_minimum_required(VERSION 3.21)\nproject(Dep)\nadd_library(answer SHARED answer.cpp)\ntarget_include_directories(answer PUBLIC .)");
    t.write("dep/answer.cpp", "int answer(){return 42;}");
    t.write("dep/answer.hpp", "int answer();");
    t.write(
        "app/src/main.crb",
        r#"fn main()i64{
        let result:i64=0;
        unchecked { @c++(includes={"answer.hpp"}) { ${result}=answer(); } }
        return result;
    }"#,
    );
    success(t.run(&["build", "app", "-o", "custom path"]));
    assert_eq!(
        Command::new(t.0.join("custom path"))
            .status()
            .unwrap()
            .code(),
        Some(42)
    );
}

#[cfg(unix)]
#[test]
fn missing_cmake_is_only_an_error_at_native_build_time() {
    let t = Temp::new();
    manifest(&t, "lib={path='../dep'}");
    t.write("app/src/main.crb", "fn main(){}");
    t.write("dep/CMakeLists.txt", "add_library(answer INTERFACE)");
    // The absolute compiler stub can report its family with an empty PATH.
    // No CMake, shell helper or platform compiler is available on that PATH.
    use std::os::unix::fs::PermissionsExt;
    t.write("cxx", "#!/bin/sh\necho clang\n");
    fs::set_permissions(t.0.join("cxx"), fs::Permissions::from_mode(0o755)).unwrap();
    let command = |action| {
        t.command()
            .env("PATH", t.0.join("empty"))
            .env("CXX", t.0.join("cxx"))
            .args([action, "app"])
            .output()
            .unwrap()
    };
    success(command("check"));
    success(command("emit-cpp"));
    let failure = command("build");
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stderr).contains("cannot run cmake"));
    assert!(!t.0.join("app/build/app").exists());
}

#[test]
fn vector_adapter_constructs_inline_items_for_corbo_cleanup() {
    let t = Temp::new();
    manifest(&t, "kit={path='../kit',build='cmake'}");
    t.write(
        "kit/CMakeLists.txt",
        r#"cmake_minimum_required(VERSION 3.21)
project(Kit LANGUAGES CXX)
add_library(kit INTERFACE)
target_include_directories(kit INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}")"#,
    );
    t.write(
        "kit/item.hpp",
        r#"#include <corbo/vector.hpp>
#include <cstdio>
struct Item {};
template<> struct corbo::VectorItem<Item> {
    static constexpr uint64_t stride = 8, alignment = 8;
    static auto map(CorboBinding slot) noexcept {
        return corbo::VectorItem<int64_t>::map(slot);
    }
    static void construct(CorboBinding slot, int64_t n) noexcept { map(slot).store(n); }
    static void destroy(CorboBinding slot) noexcept { std::putchar(int(map(slot).load())); }
};"#,
    );
    t.write(
        "app/src/main.crb",
        r#"use std::Vector;
#(datastack:region_size=1K)
struct Item {
    value: i64;
    new(n: read i64) { self.value = n; }
    fn clean(self) {
        let n = self.value;
        unchecked { @c++(includes={"stdio.h"}) { putchar(int(${n})); } }
    }
}
fn main() i64 {
    if Item::SIZE != 8 { return 1; }
    if Item::ALIGN != 8 { return 2; }
    let items = Vector<Item>::new();
    items.push(65);
    unchecked {
        let p = addrof(items);
        @c++(includes={"item.hpp"}) {
            auto* s = runtime.context.workspace;
            auto field = corbo_address_import(s, reinterpret_cast<uintptr_t>(${p}), 16, 8);
            auto v = corbo::Vector<::Item>::attach({s, field});
            v.drop_last();
            v.push(66);
            auto local = runtime.create<corbo::Vector<::Item>>();
            local.push(67);
        }
    }
    if items.len() != 1 { return 3; }
    items.drop_last();
    return 42;
}"#,
    );
    success(
        t.command()
            .env(
                "CORBO_STDLIB_DIR",
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib/src"),
            )
            .args(["build", "app"])
            .output()
            .unwrap(),
    );
    let result = Command::new(t.0.join(format!("app/build/app{}", std::env::consts::EXE_SUFFIX)))
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(42));
    // C++ drops A, local C++ cleanup drops C, Corbo then drops B.
    assert_eq!(result.stdout, b"ACB");
}
