//! Remember an installed macOS SDK that worked around a linker/TAPI mismatch.
//! A cache entry can only reorder the same SDKs the fallback would try anyway.
use super::{PackageError, write_atomic};
use crate::driver::profile::Flags;
use std::{
    env,
    ffi::OsStr,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn incompatible(output: &Output) -> bool {
    let stderr = String::from_utf8_lossy(&output.stderr);
    !output.status.success() && stderr.contains("unknown architecture") && stderr.contains("tapi")
}

fn selection_file(
    cache: &Path,
    compiler: &OsStr,
    version: &str,
    flags: &Flags,
    cmake: bool,
) -> PathBuf {
    let mut key = DefaultHasher::new();
    (env::consts::ARCH, compiler, version, cmake).hash(&mut key);
    (&flags.generated, &flags.runtime, &flags.link).hash(&mut key);
    for name in [
        "PATH",
        "DEVELOPER_DIR",
        "MACOSX_DEPLOYMENT_TARGET",
        "TOOLCHAINS",
        "CC",
        "CFLAGS",
        "CXXFLAGS",
        "LDFLAGS",
        "CMAKE_GENERATOR",
    ] {
        env::var_os(name).hash(&mut key);
    }
    cache
        .join("macos-sdk-v1")
        .join(format!("{:016x}", key.finish()))
}

struct Installed {
    candidates: Vec<PathBuf>,
    fingerprint: u64,
}

impl Installed {
    fn discover() -> Option<Self> {
        let output = Command::new("xcrun").arg("--show-sdk-path").output().ok()?;
        if !output.status.success() {
            return None;
        }
        let default = Path::new(std::str::from_utf8(&output.stdout).ok()?.trim());
        if !default.is_absolute() {
            return None;
        }
        let mut candidates: Vec<_> = fs::read_dir(default.parent()?)
            .ok()?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| {
                p != default
                    && p.is_dir()
                    && p.file_name()
                        .is_some_and(|s| s.to_string_lossy().starts_with("MacOSX"))
                    && p.extension().is_some_and(|s| s == "sdk")
            })
            .collect();
        candidates.sort_unstable_by(|a, b| b.cmp(a));

        // Include alias destinations so an SDK update behind MacOSX.sdk
        // invalidates the hint even when no directory names changed.
        let mut hash = DefaultHasher::new();
        for path in std::iter::once(default).chain(candidates.iter().map(PathBuf::as_path)) {
            path.hash(&mut hash);
            fs::canonicalize(path).ok().hash(&mut hash);
            fs::metadata(path)
                .and_then(|m| m.modified())
                .ok()
                .hash(&mut hash);
        }
        Some(Self {
            candidates,
            fingerprint: hash.finish(),
        })
    }

    fn hint(&self, index: usize) -> String {
        format!("{:016x} {index}", self.fingerprint)
    }
}

pub(super) fn compile(
    cache: &Path,
    compiler: &OsStr,
    version: &str,
    flags: &Flags,
    cmake: bool,
    build: impl Fn(Option<&Path>) -> Result<Output, PackageError>,
) -> Result<Output, PackageError> {
    let file = selection_file(cache, compiler, version, flags, cmake);
    let hint = fs::read_to_string(&file).ok();
    // Common case on compatible toolchains: no hint, no xcrun subprocess.
    let installed = std::cell::LazyCell::new(Installed::discover);
    let previous = hint.as_ref().and_then(|text| {
        let sdks = installed.as_ref()?;
        sdks.candidates
            .iter()
            .enumerate()
            .find(|(index, _)| *text == sdks.hint(*index))
            .map(|(_, sdk)| sdk)
    });
    if let Some(sdk) = previous {
        let output = build(Some(sdk))?;
        if !incompatible(&output) {
            return Ok(output);
        }
        let _ = fs::remove_file(&file);
    }

    let mut output = build(None)?;
    if !incompatible(&output) {
        return Ok(output);
    }
    if let Some(sdks) = installed.as_ref() {
        for (index, sdk) in sdks.candidates.iter().enumerate() {
            if Some(sdk) == previous {
                continue;
            }
            output = build(Some(sdk))?;
            if output.status.success() {
                if fs::create_dir_all(file.parent().unwrap()).is_ok() {
                    let _ = write_atomic(&file, &sdks.hint(index));
                }
                break;
            }
            if !incompatible(&output) {
                break;
            }
        }
    }
    Ok(output)
}
