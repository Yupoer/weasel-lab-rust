use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use weasel_rime_engine::DataMode;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

/// Per-user runtime data root of an installed Weasel Rust, under `%LOCALAPPDATA%`.
pub(crate) fn installed_root() -> io::Result<PathBuf> {
    let base = env::var_os("LOCALAPPDATA").ok_or_else(|| invalid("LOCALAPPDATA is required"))?;
    Ok(PathBuf::from(base).join("WeaselRustLab").join("runtime"))
}

#[derive(Clone)]
pub(crate) struct Config {
    pub dll: PathBuf,
    pub shared: PathBuf,
    pub user: PathBuf,
    pub mode: DataMode,
}

impl Config {
    pub fn read(mut args: impl Iterator<Item = OsString>) -> io::Result<Self> {
        let mut dll = None;
        let mut root = None;
        let mut mode = DataMode::AlreadyDeployed;
        let usage = || {
            invalid(
                "usage: weasel-native-server --rime-dll <absolute trusted DLL> --data-root <absolute isolated root> [--deploy]",
            )
        };
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--rime-dll") if dll.is_none() => {
                    dll = Some(PathBuf::from(args.next().ok_or_else(usage)?))
                }
                Some("--data-root") if root.is_none() => {
                    root = Some(PathBuf::from(args.next().ok_or_else(usage)?))
                }
                Some("--deploy") if matches!(mode, DataMode::AlreadyDeployed) => {
                    mode = DataMode::Deploy
                }
                _ => return Err(usage()),
            }
        }
        let dll = dll.ok_or_else(usage)?;
        if !dll.is_absolute() {
            return Err(invalid(
                "the explicitly trusted librime DLL path must be absolute",
            ));
        }
        let root = root.ok_or_else(usage)?;
        Self::from_paths(dll, root, mode)
    }

    pub fn installed() -> io::Result<Self> {
        let image = env::current_exe()?;
        let program = image
            .parent()
            .ok_or_else(|| invalid("server path has no directory"))?;
        Self::from_paths(
            program.join("rime.dll"),
            installed_root()?,
            DataMode::AlreadyDeployed,
        )
    }

    fn from_paths(dll: PathBuf, root: PathBuf, mode: DataMode) -> io::Result<Self> {
        if !root.is_absolute()
            || !matches!(root.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
        {
            return Err(invalid(
                "data root must be an absolute path on a local drive",
            ));
        }
        let root = std::path::absolute(root)?;
        reject_live_data(&root)?;

        // Check from the drive down so none of the metadata lookups traverse a junction.
        let ancestors: Vec<_> = root.ancestors().filter(|p| p.has_root()).collect();
        for ancestor in ancestors.into_iter().rev() {
            if !unlinked_metadata(ancestor)?.is_dir() {
                return Err(invalid(format!("not a directory: {}", ancestor.display())));
            }
        }
        // The second comparison also catches aliases such as NTFS short names.
        reject_live_data(&fs::canonicalize(&root)?)?;

        let marker = root.join(".weasel-rust-owner");
        if !unlinked_metadata(&marker)?.is_file()
            || fs::read_to_string(marker)?.trim() != "weasel-rust-v1"
        {
            return Err(invalid("incorrect .weasel-rust-owner marker"));
        }
        let shared = root.join("shared");
        let user = root.join("user");
        for directory in [&shared, &user] {
            if !unlinked_metadata(directory)?.is_dir() {
                return Err(invalid(format!("not a directory: {}", directory.display())));
            }
            let mut dirs = vec![directory.to_owned()];
            while let Some(dir) = dirs.pop() {
                for entry in fs::read_dir(dir)? {
                    let entry = entry?;
                    let path = entry.path();
                    // Windows provides the attributes in the directory listing.
                    let metadata = entry.metadata()?;
                    reject_reparse_point(&path, &metadata)?;
                    if metadata.is_dir() {
                        dirs.push(path);
                    }
                }
            }
        }
        Ok(Self {
            dll,
            shared,
            user,
            mode,
        })
    }
}

fn invalid(message: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn unlinked_metadata(path: &Path) -> io::Result<fs::Metadata> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?;
    reject_reparse_point(path, &metadata)?;
    Ok(metadata)
}

fn reject_reparse_point(path: &Path, metadata: &fs::Metadata) -> io::Result<()> {
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(invalid(format!(
            "reparse point in data path: {}",
            path.display()
        )));
    }
    Ok(())
}

pub(crate) fn reject_live_data(root: &Path) -> io::Result<()> {
    let comparison_path = |path: &Path| {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text).to_lowercase())
    };
    let root = comparison_path(root);
    let appdata = env::var_os("APPDATA").ok_or_else(|| invalid("APPDATA is required"))?;
    let roaming = PathBuf::from(appdata);
    let blocked = [roaming.join("Rime"), roaming.join("Rime-WeaselLab")]
        .into_iter()
        .chain(
            ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
                .into_iter()
                .filter_map(env::var_os)
                .map(PathBuf::from),
        );
    for path in blocked {
        let path = comparison_path(&path);
        if root.starts_with(&path) || path.starts_with(&root) {
            return Err(invalid(
                "the data root overlaps a live Rime directory or a system installation directory",
            ));
        }
    }
    Ok(())
}
