//! Native artifact construction and atomic publication, using packaged runtime sources.
mod cmake;
mod runtime;
#[cfg(target_os = "macos")]
mod sdk;
use crate::package::{Graph, PackageError};
use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
struct Workspace(PathBuf);
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn workspace(parent: &Path) -> Result<Workspace, PackageError> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    loop {
        let path = parent.join(format!(
            ".corboc-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(Workspace(path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(PackageError::io(&path, e)),
        }
    }
}
fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}
pub(super) fn write_atomic(path: &Path, data: impl AsRef<[u8]>) -> Result<(), PackageError> {
    let work = workspace(parent(path))?;
    let file = work.0.join("payload");
    std::fs::write(&file, data).map_err(|e| PackageError::io(&file, e))?;
    std::fs::rename(file, path).map_err(|e| PackageError::io(path, e))
}
pub(super) fn build(
    path: &Path,
    cpp: &str,
    library: Option<(&str, &str)>,
    graph: &Graph,
    cache: &Path,
    cxx: Option<&std::ffi::OsStr>,
    jobs: Option<NonZeroUsize>,
    optimization: &super::profile::OptimizationOptions,
    target: crate::program::Target,
) -> Result<(), PackageError> {
    if let Some((name, _)) = library {
        if path.extension().is_none_or(|ext| ext != "a") {
            return Err(PackageError::new(
                path,
                format!("use -o lib{name}.a for a static library"),
            ));
        }
    }
    let setup_timing = crate::timing::Span::new("native.setup");
    let work = workspace(parent(path))?;
    let src = work.0.join("src");
    let runtime = [
        (
            "include/corbo/runtime.h",
            include_str!("../../../stdlib/native/runtime/include/corbo/runtime.h"),
        ),
        (
            "include/corbo/runtime.hpp",
            include_str!("../../../stdlib/native/runtime/include/corbo/runtime.hpp"),
        ),
        (
            "include/corbo/boot.hpp",
            include_str!("../../../stdlib/native/runtime/include/corbo/boot.hpp"),
        ),
        (
            "include/corbo/sync.hpp",
            include_str!("../../../stdlib/native/runtime/include/corbo/sync.hpp"),
        ),
        (
            "include/corbo/sequence.hpp",
            include_str!("../../../stdlib/native/runtime/include/corbo/sequence.hpp"),
        ),
        (
            "include/corbo/vector.hpp",
            include_str!("../../../stdlib/native/runtime/include/corbo/vector.hpp"),
        ),
        (
            "src/internal.hpp",
            include_str!("../../../stdlib/native/runtime/src/internal.hpp"),
        ),
        (
            "src/platform.cpp",
            include_str!("../../../stdlib/native/runtime/src/platform.cpp"),
        ),
        (
            "src/memory.cpp",
            include_str!("../../../stdlib/native/runtime/src/memory.cpp"),
        ),
        (
            "src/async.cpp",
            include_str!("../../../stdlib/native/runtime/src/async.cpp"),
        ),
        (
            "src/boot.cpp",
            include_str!("../../../stdlib/native/runtime/src/boot.cpp"),
        ),
    ];
    if graph.native.directories.is_empty() {
        for (file, text) in runtime.into_iter().chain([("program.cpp", cpp)]) {
            let path = work.0.join(file);
            std::fs::create_dir_all(path.parent().unwrap())
                .and_then(|_| std::fs::write(&path, text))
                .map_err(|e| PackageError::io(&path, e))?;
        }
    }
    let windows = target.os == crate::program::OperatingSystem::Windows;
    let executable = work.0.join(if library.is_some() {
        "program.a"
    } else if windows {
        "program.exe"
    } else {
        "program"
    });
    let compiler = cxx
        .map(|s| s.to_owned())
        .or_else(|| std::env::var_os("CXX"))
        .unwrap_or("c++".into());
    let host = super::native_target()?;
    if target != host && cxx.is_none() && std::env::var_os("CXX").is_none() {
        return Err(PackageError::new(
            path,
            "cross builds require an explicit cross C++ toolchain via --cxx or CXX",
        ));
    }
    let version = Command::new(&compiler)
        .arg("--version")
        .output()
        .map_err(|e| PackageError::new(path, format!("C++ compiler {:?}: {e}", compiler)))?;
    let version = format!(
        "{}{}",
        String::from_utf8_lossy(&version.stdout),
        String::from_utf8_lossy(&version.stderr)
    )
    .to_ascii_lowercase();
    let family = if version.contains("clang") {
        super::profile::Toolchain::Clang
    } else if version.contains("gcc")
        || version.contains("g++")
        || version.contains("free software foundation")
    {
        super::profile::Toolchain::Gcc
    } else {
        return Err(PackageError::new(
            path,
            "selected C++ toolchain must support the GCC/Clang backend profile",
        ));
    };
    let flags = optimization
        .flags(family, target, host)
        .map_err(|e| PackageError::new(path, e))?;
    let limit =
        jobs.unwrap_or_else(|| std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN));
    let consumer = if graph.native.directories.is_empty() {
        None
    } else {
        let root = &graph.packages[&graph.root_name].root;
        Some(cmake::Consumer {
            projects: &graph.native,
            archive: library.is_some(),
            root,
            compiler: &compiler,
            compiler_version: &version,
            // Omit --parallel for a user-configured CMake limit, unless
            // this invocation explicitly overrides it with --jobs.
            jobs: jobs.or_else(|| {
                std::env::var_os("CMAKE_BUILD_PARALLEL_LEVEL")
                    .is_none()
                    .then_some(limit)
            }),
            inputs: cmake::input_key(&graph.native, root, path, &runtime)?,
            target,
            profile: optimization.profile,
            flags: &flags,
        })
    };
    drop(setup_timing);
    let compile = |sdk: Option<&Path>| -> Result<std::process::Output, PackageError> {
        if let Some(consumer) = &consumer {
            return consumer.compile(&runtime, cpp, &executable, sdk);
        }
        let directory = runtime::directory(
            cache,
            &runtime,
            &compiler,
            &version,
            &flags.runtime,
            target,
            sdk,
        );
        let mut pending = Vec::new();
        let mut units = Vec::new();
        let mut objects = vec![];
        for (index, source) in [
            work.0.join("program.cpp"),
            src.join("platform.cpp"),
            src.join("memory.cpp"),
            src.join("async.cpp"),
            src.join("boot.cpp"),
        ]
        .iter()
        .enumerate()
        {
            let object = work.0.join(format!("unit{index}.o"));
            if index != 0 {
                let entry = directory.join(source.file_stem().unwrap());
                if crate::timing::measure("native.runtime.lookup", || {
                    runtime::restore(&entry, &object)
                }) {
                    objects.push(object);
                    continue;
                }
                pending.push((entry, object.clone()));
            }
            units.push((index, source.clone(), object.clone()));
            objects.push(object);
        }
        let compile_unit = |(index, source, object): &(usize, PathBuf, PathBuf)| {
            let mut command = Command::new(&compiler);
            command
                .args(if *index == 0 {
                    &flags.generated
                } else {
                    &flags.runtime
                })
                .arg("-I")
                .arg(work.0.join("include"))
                .arg("-c")
                .arg(source)
                .arg("-o")
                .arg(object);
            if let Some(sdk) = sdk {
                command.arg("-isysroot").arg(sdk);
            }
            let stage = [
                "native.program",
                "native.runtime.platform",
                "native.runtime.memory",
                "native.runtime.async",
                "native.runtime.boot",
            ][*index];
            crate::timing::measure(stage, || command.output())
                .map_err(|e| PackageError::new(path, format!("C++ compiler {:?}: {e}", compiler)))
        };
        // A warm build normally has only program.cpp left. Avoid dispatch
        // overhead there and preserve fail-fast behavior for serial builds.
        if limit.get() == 1 || units.len() == 1 {
            for unit in &units {
                let output = compile_unit(unit)?;
                if !output.status.success() {
                    return Ok(output);
                }
            }
        } else {
            let parent = crate::timing::parent_context();
            let results = crate::batch::run_batch(&units, limit.get(), |unit| {
                crate::timing::with_parent(parent, || compile_unit(unit))
            })
            .map_err(|_| PackageError::new(path, "native compilation worker failed"))?;
            // No compiler process can still be writing when we retry an SDK,
            // link, or release the workspace. Report errors in source order.
            for result in results {
                let output = result?;
                if !output.status.success() {
                    return Ok(output);
                }
            }
        }
        let output = if library.is_some() {
            let ar = std::env::var_os("AR").unwrap_or("ar".into());
            crate::timing::measure("native.archive", || {
                Command::new(ar)
                    .arg("rcs")
                    .arg(&executable)
                    .args(&objects)
                    .output()
            })
            .map_err(|e| PackageError::new(path, format!("native archiver: {e}")))?
        } else {
            let mut command = Command::new(&compiler);
            command
                .args(&flags.link)
                .args(&objects)
                .arg("-o")
                .arg(&executable);
            if windows {
                // Import libraries must follow their consumers for MinGW.
                command.args(["-lws2_32", "-lbcrypt", "-ladvapi32"]);
            }
            if let Some(sdk) = sdk {
                command.arg("-isysroot").arg(sdk);
            }
            crate::timing::measure("native.link", || command.output())
                .map_err(|e| PackageError::new(path, format!("C++ linker {:?}: {e}", compiler)))?
        };
        if output.status.success() {
            for (entry, object) in pending {
                runtime::save(&entry, &object);
            }
        }
        Ok(output)
    };
    #[cfg(not(target_os = "macos"))]
    let output = compile(None)?;
    #[cfg(target_os = "macos")]
    let output = if target == host
        && std::env::var_os("SDKROOT").is_none()
        && !(consumer.is_some() && std::env::var_os("CMAKE_TOOLCHAIN_FILE").is_some())
    {
        sdk::compile(
            cache,
            &compiler,
            &version,
            &flags,
            consumer.is_some(),
            compile,
        )?
    } else {
        compile(None)?
    };
    if !output.status.success() {
        return Err(PackageError::new(
            path,
            format!(
                "native C++ compilation failed ({}):\n{}{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        ));
    }
    if let Some((name, header)) = library {
        let include = parent(path).join("include");
        std::fs::create_dir_all(include.join("corbo"))
            .map_err(|e| PackageError::io(&include, e))?;
        for (file, contents) in runtime {
            if let Some(file) = file.strip_prefix("include/") {
                write_atomic(&include.join(file), contents)?;
            }
        }
        write_atomic(&include.join(format!("{name}.hpp")), header)?;
    }
    std::fs::rename(executable, path).map_err(|e| PackageError::io(path, e))
}
