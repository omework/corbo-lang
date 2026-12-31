//! CMake consumes the same emitted program, runtime and target profile as
//! the direct compiler. Only a native build can execute dependency scripts.
use super::super::profile::{BuildProfile, Flags};
use crate::{
    package::{NativeProjects, PackageError},
    program::{Architecture, OperatingSystem, Target},
};
use std::{
    ffi::OsStr,
    fmt::Write,
    fs,
    hash::{Hash, Hasher},
    io::Read,
    path::Path,
    process::{Command, Output},
};

pub(super) struct Consumer<'a> {
    pub projects: &'a NativeProjects,
    pub archive: bool,
    pub root: &'a Path,
    pub compiler: &'a OsStr,
    pub compiler_version: &'a str,
    pub jobs: Option<std::num::NonZeroUsize>,
    pub inputs: u64,
    pub target: Target,
    pub profile: BuildProfile,
    pub flags: &'a Flags,
}

impl Consumer<'_> {
    fn project(&self) -> String {
        let mut script = String::from(include_str!("consumer.cmake"));
        // The driver validates CPU/tune names. All other flags are compiler
        // constants. CMake may raise the program's C++ level for a public header.
        let generated = self
            .flags
            .generated
            .iter()
            .filter(|s| *s != "-std=c++17")
            .cloned()
            .collect::<Vec<_>>();
        writeln!(
            script,
            "set_property(SOURCE program/program.cpp TARGET_DIRECTORY corbo_program APPEND PROPERTY COMPILE_OPTIONS {})",
            generated.join(" ")
        )
        .unwrap();
        writeln!(
            script,
            "target_compile_options(corbo_runtime_objects PRIVATE {})",
            self.flags.runtime.join(" ")
        )
        .unwrap();
        writeln!(
            script,
            "target_link_options(corbo_program PRIVATE {})",
            self.flags.link.join(" ")
        )
        .unwrap();
        for (i, requests) in self.projects.directories.values().enumerate() {
            // Paths and cache values are passed as process arguments. No
            // manifest string is evaluated as a CMake source fragment.
            writeln!(
                script,
                "add_subdirectory(\"${{CORBO_SOURCE_{i}}}\" dep_{i} EXCLUDE_FROM_ALL)"
            )
            .unwrap();
            for (name, targets) in requests {
                write!(script, "corbo_select(\"${{CORBO_SOURCE_{i}}}\" \"{name}\"").unwrap();
                for target in targets {
                    write!(script, " \"{target}\"").unwrap();
                }
                script.push_str(")\n");
            }
        }
        if self.target.os == OperatingSystem::Windows {
            script
                .push_str("target_link_libraries(corbo_program PRIVATE ws2_32 bcrypt advapi32)\n");
        }
        script
    }

    pub(super) fn compile(
        &self,
        runtime: &[(&str, &str)],
        cpp: &str,
        executable: &Path,
        sdk: Option<&Path>,
    ) -> Result<Output, PackageError> {
        let config = match self.profile {
            BuildProfile::Debug => "Debug",
            BuildProfile::Release => "Release",
        };
        let toolchain = std::env::var_os("CMAKE_TOOLCHAIN_FILE");
        if self.target != super::super::native_target()? && toolchain.is_none() {
            return Err(PackageError::new(
                self.root,
                "cross builds with CMake dependencies require CMAKE_TOOLCHAIN_FILE for both C and C++",
            ));
        }
        let script = self.project();
        let mut configure = Command::new("cmake");
        configure.arg(format!("-DCMAKE_BUILD_TYPE={config}"));
        let compiler = Path::new(self.compiler);
        let compiler = if compiler.components().count() > 1 {
            std::path::absolute(compiler).map_err(|e| PackageError::io(compiler, e))?
        } else {
            compiler.to_owned()
        };
        configure.arg(define("CMAKE_CXX_COMPILER", compiler.as_os_str()));
        if let Some(sdk) = sdk {
            configure.arg(define("CMAKE_OSX_SYSROOT", sdk.as_os_str()));
        }
        for (i, path) in self.projects.directories.keys().enumerate() {
            configure.arg(define(&format!("CORBO_SOURCE_{i}:PATH"), path.as_os_str()));
        }
        for (key, value) in &self.projects.variables {
            configure.arg(define(key, OsStr::new(value)));
        }
        configure.arg(if self.archive {
            "-DCORBO_LIBRARY_BUILD=ON"
        } else {
            "-DCORBO_LIBRARY_BUILD=OFF"
        });
        let os = match self.target.os {
            OperatingSystem::Macos => "Darwin",
            OperatingSystem::Linux => "Linux",
            OperatingSystem::Windows => "Windows",
        };
        let arch = match self.target.arch {
            Architecture::X86_64 => "x86_64",
            Architecture::Aarch64 => "arm64",
        };
        configure
            .arg(format!("-DCORBO_TARGET_OS={os}"))
            .arg(format!("-DCORBO_TARGET_ARCH={arch}"));
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.compiler_version.hash(&mut hash);
        self.inputs.hash(&mut hash);
        if let Some(file) = toolchain {
            let path =
                fs::canonicalize(&file).map_err(|e| PackageError::io(Path::new(&file), e))?;
            fs::read(&path)
                .map_err(|e| PackageError::io(&path, e))?
                .hash(&mut hash);
            configure.arg(define("CMAKE_TOOLCHAIN_FILE", path.as_os_str()));
        }

        // CMake handles dependencies outside the declared source trees.
        // Reconfigure even on a hit so its own input checks can run.
        script.hash(&mut hash);
        let program_script = include_str!("program.cmake");
        program_script.hash(&mut hash);
        for arg in configure.get_args() {
            arg.hash(&mut hash);
        }
        for key in [
            "CC",
            "CXXFLAGS",
            "CFLAGS",
            "LDFLAGS",
            "SDKROOT",
            "CMAKE_GENERATOR",
            "CMAKE_GENERATOR_PLATFORM",
            "CMAKE_GENERATOR_TOOLSET",
            "MACOSX_DEPLOYMENT_TARGET",
            "CMAKE_PREFIX_PATH",
            "PATH",
        ] {
            std::env::var_os(key).hash(&mut hash);
        }
        let cache = self
            .root
            .join("build/.corbo-cmake")
            .join(format!("{:016x}", hash.finish()));
        let build = cache.join("build");
        let source = cache.join("source");
        fs::create_dir_all(&source).map_err(|e| PackageError::io(&source, e))?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(cache.join("lock"))
            .map_err(|e| PackageError::io(&cache, e))?;
        lock.lock().map_err(|e| PackageError::io(&cache, e))?;
        write_changed(&source.join("CMakeLists.txt"), &script)?;
        for (file, text) in runtime {
            write_changed(&source.join(file), text)?;
        }
        let program = source.join("program");
        write_changed(&program.join("CMakeLists.txt"), program_script)?;
        let unit = program.join("program.cpp");
        let binary = build
            .join("out")
            .join(config)
            .join(executable.file_name().unwrap());
        // Make may miss same-tick changes. Invalidate this target before
        // replacing its input, including when reverting a failed edit. Only
        // the private consumer output is discarded, never the published file.
        if !fs::read(&unit).is_ok_and(|bytes| bytes == cpp.as_bytes()) {
            let objects = build.join("corbo_app_private");
            // Dependencies can place their own artifacts under out/. Only
            // remove our staging file there, preserving other products.
            if objects
                .try_exists()
                .map_err(|e| PackageError::io(&objects, e))?
            {
                fs::remove_dir_all(&objects).map_err(|e| PackageError::io(&objects, e))?;
            }
            if binary
                .try_exists()
                .map_err(|e| PackageError::io(&binary, e))?
            {
                fs::remove_file(&binary).map_err(|e| PackageError::io(&binary, e))?;
            }
            super::write_atomic(&unit, cpp)?;
        }
        configure.arg("-S").arg(&source).arg("-B").arg(&build);
        let output = invoke(&mut configure, &cache, "native.cmake.configure")?;
        if !output.status.success() {
            return Ok(output);
        }
        // Scheduling does not change the configuration or cache identity.
        let mut command = Command::new("cmake");
        command
            .arg("--build")
            .arg(&build)
            .args(["--config", config, "--target", "corbo_program"]);
        if let Some(jobs) = self.jobs {
            command.arg("--parallel").arg(jobs.to_string());
        }
        let output = invoke(&mut command, &cache, "native.cmake.build")?;
        if output.status.success() {
            fs::copy(&binary, executable).map_err(|e| PackageError::io(&binary, e))?;
        }
        Ok(output)
    }
}

/// Make generators can miss two writes in the same timestamp tick. Include
/// dependency contents and embedded runtime in the configuration key.
/// The application changes independently inside the locked build tree.
/// Compute this once, even when the SDK probe retries several configurations.
pub(super) fn input_key(
    projects: &NativeProjects,
    root: &Path,
    output: &Path,
    runtime: &[(&str, &str)],
) -> Result<u64, PackageError> {
    let output = crate::package::absolute(output)?;
    let build = root.join("build");
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    runtime.hash(&mut hash);
    let mut pending = projects.directories.keys().cloned().collect::<Vec<_>>();
    let mut buffer = [0; 65536];
    while let Some(dir) = pending.pop() {
        let mut entries = fs::read_dir(&dir)
            .and_then(|it| it.collect::<Result<Vec<_>, _>>())
            .map_err(|e| PackageError::io(&dir, e))?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            if path == build || path == output || entry.file_name() == ".git" {
                continue;
            }
            let kind = entry.file_type().map_err(|e| PackageError::io(&path, e))?;
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            if kind.is_symlink() {
                fs::read_link(&path)
                    .map_err(|e| PackageError::io(&path, e))?
                    .hash(&mut hash);
            }
            if !kind.is_file() && !(kind.is_symlink() && path.is_file()) {
                continue;
            }
            path.hash(&mut hash);
            let mut input = fs::File::open(&path).map_err(|e| PackageError::io(&path, e))?;
            loop {
                let n = input
                    .read(&mut buffer)
                    .map_err(|e| PackageError::io(&path, e))?;
                if n == 0 {
                    break;
                }
                hash.write(&buffer[..n]);
            }
        }
    }
    Ok(hash.finish())
}

fn define(key: &str, value: &OsStr) -> std::ffi::OsString {
    let mut arg = std::ffi::OsString::from(format!("-D{key}="));
    arg.push(value);
    arg
}

fn write_changed(path: &Path, text: &str) -> Result<(), PackageError> {
    if fs::read(path).is_ok_and(|bytes| bytes == text.as_bytes()) {
        return Ok(());
    }
    fs::create_dir_all(path.parent().unwrap())
        .and_then(|_| fs::write(path, text))
        .map_err(|e| PackageError::io(path, e))
}

fn invoke(command: &mut Command, dir: &Path, stage: &'static str) -> Result<Output, PackageError> {
    crate::timing::measure(stage, || command.current_dir(dir).output())
        .map_err(|e| PackageError::new(dir, format!("cannot run cmake for {stage}: {e}")))
}
