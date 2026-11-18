use std::fs::{self, Metadata};
use std::io;
use std::os::windows::{fs::MetadataExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use weasel_rime_engine::{DataMode, Engine};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

use crate::data::Config;
use crate::deploy::stabilize_shared_config_times;

pub(crate) const COMPILE_SELECTION: &str = "--compile-selection";
const PREFIX: &str = ".weasel-rust-selection-";
const COPIED: &str = ".source-build";
const COMPILED: &str = ".compiled-build";
const PREVIOUS: &str = "previous-build";
const OWNER: &str = ".weasel-rust-owner";
const OWNER_ID: &str = "weasel-rust-v1";

pub(crate) struct Stage {
    root: PathBuf,
    id: u64,
}

impl Stage {
    pub(crate) fn prepare(config: &Config) -> io::Result<Self> {
        let id = u64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(io::Error::other)?
                .as_nanos(),
        )
        .map_err(io::Error::other)?;
        let root = data_root(config).join(stage_name(id));
        fs::create_dir(&root)?;
        let stage = Self { root, id };
        if let Err(error) = stage.build(config) {
            return match stage.remove() {
                Ok(()) => Err(error),
                Err(cleanup) => Err(io::Error::other(format!(
                    "{error}; could not remove the private build: {cleanup}"
                ))),
            };
        }
        Ok(stage)
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn finish(self) -> io::Result<()> {
        let stage = checked_child(
            self.root.parent().expect("stage has a parent"),
            &stage_name(self.id),
        )?;
        let user = checked_child(&stage, "user")?;
        if metadata(&user.join("build"))?.is_some() {
            return Err(io::Error::other("the private build was not published"));
        }
        let live_user = checked_child(stage.parent().expect("checked stage parent"), "user")?;
        checked_child(&live_user, "build")?;
        self.remove()
    }

    fn build(&self, config: &Config) -> io::Result<()> {
        let live_build = config.user.join("build");
        let before = build_stamp(&live_build)?;
        copy_data(&config.shared, &self.root.join("shared"), false)?;
        copy_data(&config.user, &self.root.join("user"), false)?;
        if build_stamp(&live_build)? != before {
            return Err(io::Error::other(
                "the deployed build changed while preparing settings",
            ));
        }
        fs::write(self.root.join(OWNER), OWNER_ID)?;
        fs::write(self.root.join(COPIED), before)?;
        let output = Command::new(std::env::current_exe()?)
            .arg(COMPILE_SELECTION)
            .arg("--rime-dll")
            .arg(&config.dll)
            .arg("--data-root")
            .arg(&self.root)
            .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "could not build the selected schemas: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(())
    }

    fn remove(&self) -> io::Result<()> {
        let verified = checked_child(
            self.root.parent().expect("stage has a parent"),
            &stage_name(self.id),
        )?;
        fs::remove_dir_all(verified)
    }
}

pub(crate) fn compile(config: &Config) -> io::Result<()> {
    let root = data_root(config);
    let name = root.file_name().and_then(|name| name.to_str());
    if !name.is_some_and(|name| {
        name.strip_prefix(PREFIX)
            .and_then(|suffix| u64::from_str_radix(suffix, 16).ok())
            .is_some_and(|id| name == stage_name(id))
    }) {
        return Err(io::Error::other(
            "expected a private settings build directory",
        ));
    }
    let copied = root.join(COPIED);
    require_file(&copied)?;
    stabilize_shared_config_times(&config.shared)?;
    let engine = unsafe {
        Engine::open(
            &config.dll,
            &config.shared,
            &config.user,
            DataMode::AlreadyDeployed,
        )?
    };
    let expected = engine.read_schema_ids(
        &config.user.join("default.custom.yaml"),
        c"patch/schema_list",
    )?;
    if expected.is_empty() {
        return Err(io::Error::other(
            "the private build has no selected schemas",
        ));
    }
    engine.redeploy()?;
    if config.shared.join("weasel.yaml").is_file()
        && !engine.deploy_config_file(c"weasel.yaml", c"config_version")
    {
        return Err(io::Error::other("librime could not deploy weasel.yaml"));
    }
    let actual = engine.read_schema_ids(&config.user.join("build/default.yaml"), c"schema_list")?;
    if actual != expected {
        return Err(io::Error::other(
            "the private build does not match the selected schemas",
        ));
    }
    drop(engine);
    fs::rename(copied, root.join(COMPILED))
}

pub(crate) fn publish(config: &Config, id: u64) -> io::Result<()> {
    let root = data_root(config);
    let stage = checked_child(root, &stage_name(id))?;
    if contents(&stage.join(OWNER))?.as_deref() != Some(OWNER_ID.as_bytes()) {
        return Err(io::Error::other(
            "the settings build does not have its ownership marker",
        ));
    }
    let staged_user = checked_child(&stage, "user")?;
    let incoming = checked_child(&staged_user, "build")?;
    require_file(&incoming.join("default.yaml"))?;
    let stamp = stage.join(COMPILED);
    require_file(&stamp)?;
    let before = fs::read(stamp)?;
    let live_user = checked_child(root, "user")?;
    let live = live_user.join("build");
    let backup = stage.join(PREVIOUS);
    if metadata(&backup)?.is_some() {
        return Err(io::Error::other(format!(
            "a previous build must be recovered from {}",
            backup.display()
        )));
    }
    for name in ["default.custom.yaml", "weasel.custom.yaml"] {
        if contents(&staged_user.join(name))? != contents(&live_user.join(name))? {
            return Err(io::Error::other(
                "settings changed while the schemas were building",
            ));
        }
    }
    build_stamp(&incoming)?;
    if build_stamp(&live)? != before {
        return Err(io::Error::other(
            "the deployed build changed while the schemas were building",
        ));
    }
    let had_build = !before.is_empty();
    if had_build {
        checked_child(&live_user, "build")?;
        fs::rename(&live, &backup)?;
    }
    if let Err(error) = fs::rename(&incoming, &live) {
        if had_build && let Err(rollback) = fs::rename(&backup, &live) {
            return Err(io::Error::other(format!(
                "could not publish the settings build ({error}) or restore the old build ({rollback}); it remains at {}",
                backup.display()
            )));
        }
        return Err(error);
    }
    Ok(())
}

fn data_root(config: &Config) -> &Path {
    config.user.parent().expect("validated runtime directory")
}

fn stage_name(id: u64) -> String {
    format!("{PREFIX}{id:016x}")
}

fn checked_child(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let path = parent.join(name);
    if !metadata(&path)?.is_some_and(|metadata| metadata.is_dir()) {
        return Err(io::Error::other(format!(
            "missing data directory: {}",
            path.display()
        )));
    }
    let canonical = fs::canonicalize(&path)?;
    if canonical.parent() != Some(fs::canonicalize(parent)?.as_path())
        || canonical.file_name() != path.file_name()
    {
        return Err(io::Error::other(format!(
            "data directory escaped its parent: {}",
            path.display()
        )));
    }
    Ok(canonical)
}

fn metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(entry) => {
            reject_link(path, &entry)?;
            Ok(Some(entry))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn reject_link(path: &Path, metadata: &Metadata) -> io::Result<()> {
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other(format!(
            "reparse point in settings build: {}",
            path.display()
        )));
    }
    Ok(())
}

fn require_file(path: &Path) -> io::Result<()> {
    if !metadata(path)?.is_some_and(|metadata| metadata.is_file()) {
        return Err(io::Error::other(format!(
            "missing settings build file: {}",
            path.display()
        )));
    }
    Ok(())
}

fn contents(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match metadata(path)? {
        Some(metadata) if metadata.is_file() => fs::read(path).map(Some),
        None => Ok(None),
        Some(_) => Err(io::Error::other(format!(
            "not a settings file: {}",
            path.display()
        ))),
    }
}

fn keep_private(name: &str) -> bool {
    matches!(name, "sync" | "trash" | "installation.yaml" | "user.yaml")
        || name.contains(".userdb")
        || name.starts_with(".weasel-rust-dict-")
}

fn copy_data(source: &Path, target: &Path, generated: bool) -> io::Result<()> {
    fs::create_dir(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let lowercase = name.to_ascii_lowercase();
        let text = lowercase.to_string_lossy();
        if keep_private(&text) {
            continue;
        }
        let path = entry.path();
        let metadata = entry.metadata()?;
        reject_link(&path, &metadata)?;
        let destination = target.join(name);
        if metadata.is_dir() {
            copy_data(&path, &destination, generated || text == "build")?;
        } else if generated
            || text.rsplit_once('.').is_some_and(|(_, ext)| {
                matches!(ext, "yaml" | "txt" | "lua" | "json" | "ocd" | "ocd2")
            })
        {
            // CopyFileEx preserves the timestamps librime uses to reuse an existing build.
            fs::copy(path, destination)?;
        }
    }
    Ok(())
}

fn build_stamp(root: &Path) -> io::Result<Vec<u8>> {
    let Some(root_metadata) = metadata(root)? else {
        return Ok(Vec::new());
    };
    if !root_metadata.is_dir() {
        return Err(io::Error::other(format!(
            "not a build directory: {}",
            root.display()
        )));
    }
    let mut entries = vec![(
        PathBuf::new(),
        true,
        root_metadata.last_write_time(),
        root_metadata.creation_time(),
        root_metadata.len(),
    )];
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let metadata = entry.metadata()?;
            reject_link(&path, &metadata)?;
            if keep_private(&entry.file_name().to_ascii_lowercase().to_string_lossy()) {
                return Err(io::Error::other("the build directory contains user data"));
            }
            if metadata.is_dir() {
                dirs.push(path.clone());
            }
            entries.push((
                path.strip_prefix(root)
                    .expect("entry is below build")
                    .to_owned(),
                metadata.is_dir(),
                metadata.last_write_time(),
                metadata.creation_time(),
                metadata.len(),
            ));
        }
    }
    entries.sort_unstable();
    Ok(format!("{entries:?}").into_bytes())
}
