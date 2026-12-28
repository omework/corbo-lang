//! Direct compiler runtime objects. CMake manages its own object target with
//! its configured flags, sysroot and generator. The two never exchange objects.
use std::{
    env,
    ffi::OsStr,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

fn identify(path: &Path, hash: &mut DefaultHasher) {
    fs::canonicalize(path).ok().hash(hash);
    if let Ok(meta) = path.metadata() {
        meta.len().hash(hash);
        meta.modified().ok().hash(hash);
    }
}

/// A program edit changes none of these inputs. The target and profile are
/// reflected in the exact runtime compiler arguments, including cross flags.
pub(super) fn directory(
    root: &Path,
    runtime: &[(&str, &str)],
    compiler: &OsStr,
    version: &str,
    flags: &[String],
    target: crate::program::Target,
    sdk: Option<&Path>,
) -> PathBuf {
    let mut hash = DefaultHasher::new();
    (
        runtime,
        compiler,
        version,
        flags,
        target.os as u8,
        target.arch as u8,
        sdk,
    )
        .hash(&mut hash);
    let command = Path::new(compiler);
    if command.components().count() > 1 {
        identify(command, &mut hash);
    } else if let Some(path) = env::var_os("PATH").and_then(|path| {
        env::split_paths(&path)
            .map(|p| p.join(command))
            .find(|p| p.is_file())
    }) {
        identify(&path, &mut hash);
    }
    for key in [
        "PATH",
        "CPATH",
        "CPLUS_INCLUDE_PATH",
        "COMPILER_PATH",
        "GCC_EXEC_PREFIX",
        "SDKROOT",
        "DEVELOPER_DIR",
        "MACOSX_DEPLOYMENT_TARGET",
        "TOOLCHAINS",
        "INCLUDE",
    ] {
        env::var_os(key).hash(&mut hash);
    }
    if let Some(path) = sdk {
        identify(path, &mut hash);
    } else if let Some(path) = env::var_os("SDKROOT") {
        identify(Path::new(&path), &mut hash);
    }
    root.join("native-runtime-v1")
        .join(format!("{:016x}", hash.finish()))
}

// Cache each complete object with an integrity check. Copy hits into the
// invocation's private workspace so concurrent replacement cannot affect link.
fn checksum(entry: &Path, bytes: &[u8]) -> [u8; 8] {
    let mut hash = DefaultHasher::new();
    entry.hash(&mut hash);
    bytes.hash(&mut hash);
    hash.finish().to_le_bytes()
}

pub(super) fn restore(entry: &Path, object: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = fs::File::open(entry) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    // The default cache can be under a shared temporary directory. Never
    // link another user's objects or trust group/world-writable cache files.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Ok(work) = super::parent(object).metadata() else {
            return false;
        };
        if meta.uid() != work.uid() || meta.mode() & 0o022 != 0 {
            return false;
        }
    }
    let mut data = Vec::new();
    if file.read_to_end(&mut data).is_err() {
        return false;
    }
    let Some((stored, bytes)) = data.split_first_chunk::<8>() else {
        return false;
    };
    !bytes.is_empty() && *stored == checksum(entry, bytes) && fs::write(object, bytes).is_ok()
}

pub(super) fn save(entry: &Path, object: &Path) {
    let Ok(bytes) = fs::read(object) else { return };
    if bytes.is_empty() || fs::create_dir_all(entry.parent().unwrap()).is_err() {
        return;
    }
    let mut data = checksum(entry, &bytes).to_vec();
    data.extend_from_slice(&bytes);
    let _ = super::write_atomic(entry, &data);
}
