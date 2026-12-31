//! Exercise the real CLI and pipeline with observable native tools.
//! These tests build only. A rendezvous proves overlap without timing thresholds.
use super::{Temp, success, timing_stages};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

fn fixture() -> Temp {
    let t = Temp::new();
    t.write("main.crb", "fn main(){}");
    t.write(
        "bin/c++",
        r#"#!/bin/sh
if [ "$1" = --version ]; then echo clang; exit 0; fi
objects=
while [ $# -gt 0 ]; do
    case "$1" in
        -o) shift; out=$1 ;;
        */unit?.o) objects="$objects ${1##*/}" ;;
    esac
    shift
done
if [ -n "$objects" ]; then
    echo "link$objects" >> "$ROOT/trace"
    echo linked > "$out"
    exit 0
fi
unit=${out##*/}
echo "begin $unit" >> "$ROOT/trace"
# Either worker can start first. Unit 1 may finish only once unit 0
# has begun, and unit 0 waits until unit 1 has logged its completion.
if [ -n "$WAIT" ]; then
    case "$unit" in
        unit0.o) touch "$ROOT/started0"; marker=finished1 ;;
        unit1.o) marker=started0 ;;
        *) marker= ;;
    esac
    i=0
    while [ -n "$marker" ] && [ ! -f "$ROOT/$marker" ]; do
        i=$((i+1))
        if [ "$i" -gt 200 ]; then echo "no second worker" >&2; exit 1; fi
        sleep 0.02
    done
fi
echo "end $unit" >> "$ROOT/trace"
if [ "$unit" = unit1.o ]; then touch "$ROOT/finished1"; fi
if [ -n "$FAIL" ] && [ "$unit" = unit0.o -o "$unit" = unit1.o ]; then
    echo "failed $unit" >&2; exit 1
fi
echo compiled > "$out"
"#,
    );
    fs::set_permissions(t.0.join("bin/c++"), fs::Permissions::from_mode(0o755)).unwrap();
    t
}

fn build(t: &Temp) -> Command {
    let mut cmd = t.command();
    cmd.env("ROOT", &t.0)
        .env("PATH", format!("{}/bin:/usr/bin:/bin", t.0.display()))
        .env("SDKROOT", "explicit")
        .env("CXX", "c++")
        .env("CORBO_TIMINGS", "1")
        .env_remove("WAIT")
        .env_remove("FAIL")
        .env_remove("CMAKE_TOOLCHAIN_FILE")
        .env_remove("CMAKE_BUILD_PARALLEL_LEVEL")
        .args(["build", "-o", "result"]);
    cmd
}

#[test]
fn direct_build_bounds_workers_joins_before_link_and_reuses_objects_across_limits() {
    let t = fixture();
    let output = build(&t)
        .env("WAIT", "1")
        .args(["main.crb", "--jobs", "2"])
        .output()
        .unwrap();
    let stages = timing_stages(&output.stderr);
    success(output);
    assert!(stages.contains(&"native.link".to_owned()));
    let trace = fs::read_to_string(t.0.join("trace")).unwrap();
    let mut active = 0;
    let mut peak = 0;
    let mut finished = 0;
    for line in trace.lines() {
        match line.split_whitespace().next().unwrap() {
            "begin" => {
                active += 1;
                peak = peak.max(active);
            }
            "end" => {
                active -= 1;
                finished += 1;
            }
            "link" => assert_eq!((active, finished), (0, 5)),
            _ => panic!("{trace}"),
        }
    }
    assert_eq!(peak, 2, "{trace}");
    let link = "link unit0.o unit1.o unit2.o unit3.o unit4.o\n";
    assert!(trace.ends_with(link), "{trace}");
    t.write("trace", "");
    success(build(&t).args(["main.crb", "-j1"]).output().unwrap());
    assert_eq!(
        fs::read_to_string(t.0.join("trace")).unwrap(),
        format!("begin unit0.o\nend unit0.o\n{link}")
    );
}

#[test]
fn parallel_failures_are_reported_in_source_order_without_linking_or_publishing() {
    let t = fixture();
    t.write("result", "previous");
    let output = build(&t)
        .env("WAIT", "1")
        .env("FAIL", "1")
        .args(["main.crb", "-j2"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("failed unit0.o"), "{errors}");
    let trace = fs::read_to_string(t.0.join("trace")).unwrap();
    assert!(trace.find("end unit1.o").unwrap() < trace.find("end unit0.o").unwrap());
    assert!(!trace.contains("link"));
    assert_eq!(fs::read_to_string(t.0.join("result")).unwrap(), "previous");
    t.write("trace", "");
    success(build(&t).args(["main.crb", "-j1"]).output().unwrap());
    let trace = fs::read_to_string(t.0.join("trace")).unwrap();
    for index in 0..5 {
        assert!(
            trace.contains(&format!("begin unit{index}.o\nend unit{index}.o\n")),
            "{trace}"
        );
    }
}

#[test]
fn cmake_jobs_follow_flag_then_environment_then_available_cpus_in_one_tree() {
    let t = fixture();
    t.write(
        "app/package.toml",
        "[package]\nname='app'\n[dependencies]\nkit={path='../kit'}",
    );
    t.write("app/src/main.crb", "fn main(){}");
    t.write("kit/CMakeLists.txt", "add_library(kit INTERFACE)");
    t.write(
        "bin/cmake",
        r#"#!/bin/sh
if [ "$1" = --build ]; then
    mkdir -p "$2/out/Release"
    echo linked > "$2/out/Release/program"
    jobs=inherit
    while [ $# -gt 0 ]; do
        if [ "$1" = --parallel ]; then shift; jobs=$1; fi
        shift
    done
    echo "$jobs" >> "$ROOT/jobs"
fi
"#,
    );
    fs::set_permissions(t.0.join("bin/cmake"), fs::Permissions::from_mode(0o755)).unwrap();
    success(build(&t).arg("app").output().unwrap());
    for args in [&["app"][..], &["app", "-j", "1"], &["app", "--jobs=2"]] {
        success(
            build(&t)
                .env("CMAKE_BUILD_PARALLEL_LEVEL", "3")
                .args(args)
                .output()
                .unwrap(),
        );
    }
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    assert_eq!(
        fs::read_to_string(t.0.join("jobs")).unwrap(),
        format!("{cpus}\ninherit\n1\n2\n")
    );
    assert_eq!(
        fs::read_dir(t.0.join("app/build/.corbo-cmake"))
            .unwrap()
            .count(),
        1
    );
}
