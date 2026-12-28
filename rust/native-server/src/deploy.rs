use std::fs::{self, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use weasel_rime_engine::deploy::Changes;
use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, FileBasicInfo, GetFileInformationByHandleEx,
};

use crate::data::Config;

const MANIFEST_NAME: &str = ".weasel-sources";
const MANIFEST_VERSION: &str = "v1";

pub(crate) fn stabilize_shared_config_times(shared: &Path) -> io::Result<()> {
    for entry in fs::read_dir(shared)? {
        let entry = entry?;
        let name = entry.file_name().to_ascii_lowercase();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.ends_with(".yaml") || name.ends_with(".dict.yaml") {
            continue;
        }
        let metadata = entry.metadata()?;
        let modified = metadata.modified()?;
        if !metadata.is_file()
            || !modified
                .duration_since(UNIX_EPOCH)
                .is_ok_and(|time| time.subsec_nanos() == 0)
        {
            continue;
        }
        let file = match OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(entry.path())
        {
            Ok(file) => file,
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) =>
            {
                continue;
            }
            Err(error) => return Err(error),
        };
        let current = file.metadata()?;
        if current.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && current.modified()? == modified
        {
            // librime rounds an approximate clock conversion to seconds.
            file.set_modified(modified + Duration::from_millis(500))?;
        }
    }
    Ok(())
}

/// Prefers our incremental deploy manifest (`build/.weasel-sources`), falling back to librime's
/// `user.yaml` `last_build_time` when no manifest has been saved yet.
pub(crate) fn last_build_time(config: &Config) -> Option<SystemTime> {
    if let Some((deployed_at, _)) = read_source_manifest(config) {
        return Some(deployed_at);
    }
    let user = fs::read_to_string(config.user.join("user.yaml")).ok()?;
    let seconds = user
        .lines()
        .find_map(|line| line.trim().strip_prefix("last_build_time:"))?
        .trim()
        .parse()
        .ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(seconds))
}

/// Lists all non-skipped source files under `shared` and `user` as sorted `(key, path)` pairs.
pub(crate) fn collect_source_files(config: &Config) -> io::Result<Vec<(String, PathBuf)>> {
    let mut files = Vec::new();
    for (prefix, root) in [("shared", &config.shared), ("user", &config.user)] {
        let mut stack = vec![(String::new(), root.to_owned())];
        while let Some((rel_dir, directory)) = stack.pop() {
            for entry in fs::read_dir(&directory)? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().to_lowercase();
                let is_root = directory == *root;
                let skip = is_root
                    && (["build", "sync", "trash", "user.yaml", "installation.yaml"]
                        .iter()
                        .any(|own| name == *own)
                        || name.ends_with(".userdb")
                        || name.starts_with(".weasel-rust-"));
                if skip {
                    continue;
                }
                let path = entry.path();
                let rel = if rel_dir.is_empty() {
                    format!("{prefix}/{name}")
                } else {
                    format!("{rel_dir}/{name}")
                };
                if entry.file_type()?.is_dir() {
                    stack.push((rel, path));
                } else {
                    files.push((rel, path));
                }
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

pub(crate) fn format_source_manifest(deployed_at: SystemTime, keys: &[String]) -> io::Result<String> {
    let nanos = deployed_at
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let mut out = format!("{MANIFEST_VERSION}\n{nanos}\n");
    for key in keys {
        out.push_str(key);
        out.push('\n');
    }
    Ok(out)
}

/// Persists `deployed_at` and the exact source file set inside `user/build/.weasel-sources` so
/// unrelated writes to `user.yaml`, `build/`, or `.userdb` never trigger a full schema rebuild.
pub(crate) fn save_source_manifest(config: &Config, deployed_at: SystemTime) -> io::Result<()> {
    let files = collect_source_files(config)?;
    let keys: Vec<String> = files.into_iter().map(|(key, _)| key).collect();
    write_source_manifest(&config.user.join("build"), deployed_at, &keys)
}

pub(crate) fn write_source_manifest(
    build_dir: &Path,
    deployed_at: SystemTime,
    keys: &[String],
) -> io::Result<()> {
    if !build_dir.is_dir() {
        return Ok(());
    }
    let text = format_source_manifest(deployed_at, keys)?;
    fs::write(build_dir.join(MANIFEST_NAME), text)
}

fn read_source_manifest(config: &Config) -> Option<(SystemTime, Vec<String>)> {
    let text = fs::read_to_string(config.user.join("build").join(MANIFEST_NAME)).ok()?;
    let mut lines = text.lines();
    if lines.next()? != MANIFEST_VERSION {
        return None;
    }
    let nanos: u128 = lines.next()?.trim().parse().ok()?;
    let secs = u64::try_from(nanos / 1_000_000_000).ok()?;
    let subsec_nanos = (nanos % 1_000_000_000) as u32;
    let deployed_at = UNIX_EPOCH + Duration::new(secs, subsec_nanos);
    let keys = lines
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    Some((deployed_at, keys))
}

/// The data sources written, replaced, added or removed since `deployed_at`. Build output, user
/// databases and the state librime writes itself are not sources.
pub(crate) fn changed_sources(config: &Config, deployed_at: SystemTime) -> Changes {
    let changed = |path: &Path| change_time(path).is_none_or(|at| at > deployed_at);
    let mut changes = Changes::default();
    if let Some((_, saved_keys)) = read_source_manifest(config) {
        let Ok(current) = collect_source_files(config) else {
            changes.listing = true;
            return changes;
        };
        let same_listing = current.len() == saved_keys.len()
            && current
                .iter()
                .zip(&saved_keys)
                .all(|((key, _), saved)| key == saved);
        changes.listing = !same_listing;
        for (_, path) in current {
            if changed(&path)
                && let Some(name) = path.file_name()
            {
                changes.names.insert(name.to_string_lossy().to_lowercase());
            }
        }
        return changes;
    }

    // Legacy fallback before `.weasel-sources` has been written once.
    let mut directories = vec![config.shared.clone(), config.user.clone()];
    changes.listing = directories.iter().any(|root| changed(root));
    while let Some(directory) = directories.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            changes.listing = true;
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                changes.listing = true;
                continue;
            };
            let name = entry.file_name().to_string_lossy().to_lowercase();
            let skip = (directory == config.user || directory == config.shared)
                && (["build", "sync", "trash", "user.yaml", "installation.yaml"]
                    .iter()
                    .any(|own| name == *own)
                    || name.ends_with(".userdb")
                    || name.starts_with(".weasel-rust-"));
            if skip {
                continue;
            }
            let path = entry.path();
            if changed(&path) {
                changes.names.insert(name);
            }
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                directories.push(path);
            }
        }
    }
    changes
}

/// NTFS moves a file's change time on every write, rename and replacement, and nothing can set
/// it back. A copied file keeps its source's modification time, which can predate the last build.
fn change_time(path: &Path) -> Option<SystemTime> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .ok()?;
    let mut basic = FILE_BASIC_INFO::default();
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            (&raw mut basic).cast(),
            size_of_val(&basic) as u32,
        )
    } == 0
    {
        return None;
    }
    // FILETIME counts 100 ns intervals from 1601.
    const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
    let since_unix = u64::try_from(basic.ChangeTime)
        .ok()?
        .checked_sub(UNIX_EPOCH_AS_FILETIME)?;
    Some(UNIX_EPOCH + Duration::from_nanos(since_unix * 100))
}

#[cfg(test)]
mod tests {
    use super::{changed_sources, last_build_time, save_source_manifest};
    use crate::data::Config;
    use std::time::{Duration, SystemTime};
    use weasel_rime_engine::DataMode;

    #[test]
    fn rewriting_user_yaml_does_not_force_a_full_rebuild_with_source_manifest() {
        let root = std::env::temp_dir().join(format!("weasel-manifest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let config = Config {
            dll: root.join("rime.dll"),
            shared: root.join("shared"),
            user: root.join("user"),
            mode: DataMode::AlreadyDeployed,
        };
        for directory in [r"shared", r"user\build", r"user\bo_mixin.userdb"] {
            std::fs::create_dir_all(root.join(directory)).unwrap();
        }
        std::fs::write(root.join(r"user\bo_mixin.dict.yaml"), "name: bo_mixin\n").unwrap();
        let deployed_at = SystemTime::now() + Duration::from_millis(50);
        std::thread::sleep(Duration::from_millis(100));
        save_source_manifest(&config, deployed_at).unwrap();

        // Simulate librime atomically rewriting user.yaml, which bumps `user`'s directory ChangeTime.
        let tmp = root.join(r"user\user.yaml.tmp");
        std::fs::write(&tmp, "var:\n  last_build_time: 1000\n").unwrap();
        std::fs::rename(&tmp, root.join(r"user\user.yaml")).unwrap();

        let recorded = last_build_time(&config).unwrap();
        let changes = changed_sources(&config, recorded);
        assert!(changes.is_empty(), "user.yaml rewrite must not trigger rebuild");

        // Adding a new dictionary file IS detected as a listing change.
        std::fs::write(root.join(r"user\extra.dict.yaml"), "name: extra\n").unwrap();
        let changes = changed_sources(&config, recorded);
        assert!(changes.listing);
        assert!(changes.names.contains("extra.dict.yaml"));

        std::fs::remove_dir_all(root).unwrap();
    }
}
