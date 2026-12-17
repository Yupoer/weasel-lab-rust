mod dialog;
pub(crate) use dialog::show;
#[cfg(test)]
mod tests;

use crate::data;
use std::ffi::CString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{SystemTime, UNIX_EPOCH};
use weasel_native_protocol::{ControlResult, DictionaryAction};
use weasel_rime_engine::{Engine, dictionary::Dictionaries};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, GetFileInformationByHandle,
};

const SNAPSHOT_EXTENSION: &str = ".userdb.txt";
/// librime starts every user dictionary snapshot with this line.
const SNAPSHOT_HEADER: &str = "# Rime user dictionary";
const DATABASE_EXTENSION: &str = ".userdb";

pub(crate) fn execute(
    engine: &Engine,
    config: &data::Config,
    action: DictionaryAction,
) -> io::Result<ControlResult> {
    let dictionaries = engine.dictionaries()?;
    match action {
        DictionaryAction::List => Ok(ControlResult::DictionaryNames(
            dictionaries
                .names()?
                .into_iter()
                .filter(|name| Name::read(name).is_ok())
                .collect(),
        )),
        DictionaryAction::Backup { dictionary } => {
            let name = Name::read(&dictionary)?;
            check_database(config, name.0, true)?;
            let (_, backup_dir) = sync_paths(config, &dictionaries)?;
            let file = backup_dir.join(format!("{}{SNAPSHOT_EXTENSION}", name.0));
            if check_owned_file(&file)? {
                // librime's TSV writer can report success when it could not open an output file.
                OpenOptions::new().write(true).open(&file)?;
            }
            dictionaries.backup(&CString::new(name.0)?)?;
            let path = file
                .to_str()
                .ok_or_else(|| invalid("無法顯示詞庫快照路徑"))?;
            if !file.is_file() || fs::metadata(&file)?.len() == 0 {
                return Err(io::Error::other("找不到已匯出的詞庫快照"));
            }
            Ok(ControlResult::File(path.to_owned()))
        }
        DictionaryAction::Restore { path } => {
            let source = selected_file(&path, &[SNAPSHOT_EXTENSION])?;
            // The owned copy contains exactly the bytes checked for the embedded name.
            let snapshot = fs::read_to_string(source)?;
            let snapshot = snapshot.strip_prefix('\u{feff}').unwrap_or(&snapshot);
            let name = snapshot_name(snapshot)?;
            check_database(config, name.0, false)?;
            check_database(config, ".temp", false)?;
            let stage = StagedFile::new(&config.user, "merge.userdb.txt")?;
            fs::write(&stage.0, snapshot)?;
            check_owned_file(&config.user.join("installation.yaml"))?;
            dictionaries.load_installation()?;
            dictionaries.restore(&stage.utf8_path()?)?;
            Ok(ControlResult::Done)
        }
        DictionaryAction::Export { dictionary, path } => {
            let name = Name::read(&dictionary)?;
            check_database(config, name.0, true)?;
            let file = selected_file(&path, &[".txt", ".tsv"])?;
            validate_export_path(file)?;
            let stage = StagedFile::new(&config.user, "export.tsv")?;
            let count = dictionaries.export(&CString::new(name.0)?, &stage.utf8_path()?)?;
            let mut contents = File::open(&stage.0)?;
            if contents.metadata()?.len() == 0 {
                return Err(io::Error::other("找不到已匯出的文字碼表"));
            }
            let mut output = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(file)?;
            let info = file_information(&output)?;
            if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || info.nNumberOfLinks != 1
            {
                return Err(invalid("匯出路徑指向連結"));
            }
            output.set_len(0)?;
            io::copy(&mut contents, &mut output)?;
            output.flush()?;
            Ok(ControlResult::Entries(count))
        }
        DictionaryAction::Import { dictionary, path } => {
            let name = Name::read(&dictionary)?;
            check_database(config, name.0, true)?;
            let mut source = File::open(selected_file(&path, &[".txt", ".tsv"])?)?;
            let stage = StagedFile::new(&config.user, "import.tsv")?;
            io::copy(&mut source, &mut File::create(&stage.0)?)?;
            let count = dictionaries.import(&CString::new(name.0)?, &stage.utf8_path()?)?;
            Ok(ControlResult::Entries(count))
        }
    }
}

pub(crate) fn verify_sync_location(engine: &Engine, config: &data::Config) -> io::Result<()> {
    let dictionaries = engine.dictionaries()?;
    let (sync, backup) = sync_paths(config, &dictionaries)?;
    let names = dictionaries.names()?;
    check_database(config, ".temp", false)?;
    for name in &names {
        let name = Name::read(name)?;
        check_database(config, name.0, true)?;
    }
    if owned_metadata(&backup)?.is_some() {
        // Sync also copies Rust YAML and text files into the active backup directory.
        for entry in fs::read_dir(&backup)? {
            let path = entry?.path();
            if !owned_metadata(&path)?.is_some_and(|metadata| metadata.is_dir()) {
                check_owned_file(&path)?;
            }
        }
    }
    if owned_metadata(&sync)?.is_some() {
        for entry in fs::read_dir(sync)? {
            let peer = entry?.path();
            if owned_metadata(&peer)?.is_some_and(|metadata| metadata.is_dir()) {
                for name in &names {
                    let file = peer.join(format!("{name}{SNAPSHOT_EXTENSION}"));
                    if check_owned_file(&file)? {
                        let snapshot = fs::read_to_string(&file)?;
                        if snapshot_name(&snapshot)?.0 != name {
                            return Err(invalid("同步快照的詞庫名稱與檔案名稱不符"));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn sync_paths(
    config: &data::Config,
    dictionaries: &Dictionaries<'_>,
) -> io::Result<(PathBuf, PathBuf)> {
    check_owned_file(&config.user.join("installation.yaml"))?;
    dictionaries.load_installation()?;
    let (sync, backup) = dictionaries.sync_directories()?;
    // Require the expected layout, not just a string prefix on an arbitrary path.
    let expected = config.user.join("sync");
    let normalize = |path: &Path| path.to_string_lossy().replace('/', "\\");
    if normalize(&sync) != normalize(&expected)
        || !backup
            .parent()
            .is_some_and(|path| normalize(path) == normalize(&expected))
    {
        return Err(invalid(
            "詞庫同步路徑必須位於小狼毫 Rust 的 user\\sync 資料夾",
        ));
    }
    Name::read(
        backup
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default(),
    )?;
    for directory in [&sync, &backup] {
        if owned_metadata(directory)?.is_some_and(|metadata| !metadata.is_dir()) {
            return Err(invalid("詞庫同步路徑不是資料夾"));
        }
    }
    Ok((sync, backup))
}

struct Name<'a>(&'a str);

impl<'a> Name<'a> {
    fn read(name: &'a str) -> io::Result<Self> {
        if !valid_component(name)
            || name.eq_ignore_ascii_case(".temp")
            || name.encode_utf16().count() > 255 - SNAPSHOT_EXTENSION.len()
        {
            return Err(invalid("無效的使用者詞庫名稱"));
        }
        Ok(Self(name))
    }
}

fn valid_component(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with([' ', '.'])
        || name
            .chars()
            .any(|ch| ch.is_control() || "\\/:<>\"|?*".contains(ch))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|number| {
                matches!(
                    number,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
}

fn snapshot_name(snapshot: &str) -> io::Result<Name<'_>> {
    if snapshot.contains(['\0', '\u{1a}']) {
        return Err(invalid("快照包含無效字元"));
    }
    let mut name = None;
    let mut db_type = None;
    for line in snapshot.split('\n') {
        // Match librime's TSV metadata syntax and its Windows text-mode input.
        let line = line.trim_end_matches(|ch: char| ch.is_ascii_whitespace() || ch == '\u{b}');
        if line == "# no comment" {
            break;
        }
        let Some((key, value)) = line.strip_prefix("#@").and_then(|s| s.split_once('\t')) else {
            continue;
        };
        let previous = match key {
            "/db_name" => name.replace(value),
            "/db_type" => db_type.replace(value),
            _ => continue,
        };
        if previous.is_some() || value.contains('\t') {
            return Err(invalid("快照中的詞庫資訊無效"));
        }
    }
    let Some(name) = name.filter(|_| db_type == Some("userdb")) else {
        return Err(invalid("不是 Rime 使用者詞庫快照"));
    };
    // Older snapshots include the DB extension. GetDbName strips from its last occurrence.
    Name::read(
        name.rsplit_once(DATABASE_EXTENSION)
            .map_or(name, |(name, _)| name),
    )
}

/// Splits a file of user dictionary snapshots, written one after another as 匯出全部詞庫 does,
/// at each snapshot header. A single snapshot is such a file too.
fn split_snapshots(text: &str) -> Vec<&str> {
    let mut starts = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_end() == SNAPSHOT_HEADER {
            starts.push(offset);
        }
        offset += line.len();
    }
    starts
        .iter()
        .zip(starts.iter().skip(1).chain([&text.len()]))
        .map(|(&start, &end)| &text[start..end])
        .collect()
}

fn check_database(config: &data::Config, name: &str, must_exist: bool) -> io::Result<()> {
    let filename = format!("{name}{DATABASE_EXTENSION}");
    let path = config.user.join(&filename);
    if let Some(metadata) = owned_metadata(&path)? {
        if !metadata.is_dir() {
            return Err(invalid("使用者詞庫不是 LevelDB 資料夾"));
        }
        for entry in fs::read_dir(path)? {
            check_owned_file(&entry?.path())?;
        }
    } else if must_exist || owned_metadata(&config.shared.join(filename))?.is_some() {
        // The librime DB resolver will fall back to the shared directory if given the chance.
        return Err(invalid("找不到小狼毫 Rust 使用者資料夾中的詞庫"));
    }
    Ok(())
}

fn selected_file<'a>(text: &'a str, extensions: &[&str]) -> io::Result<&'a Path> {
    let path = Path::new(text);
    let mut components = path.components();
    if !path.is_absolute()
        || !matches!(components.next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
        || components.any(|component| match component {
            Component::RootDir => false,
            Component::Normal(name) => !name.to_str().is_some_and(valid_component),
            _ => true,
        })
        || !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|filename| {
                let filename = filename.to_ascii_lowercase();
                extensions.iter().any(|ext| filename.ends_with(ext))
            })
    {
        return Err(invalid("請選擇本機的詞庫檔案"));
    }
    Ok(path)
}

fn validate_export_path(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .expect("selected file has an absolute directory");
    data::reject_live_data(parent)?;
    data::reject_live_data(&fs::canonicalize(parent)?)?;
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(SNAPSHOT_EXTENSION))
    {
        return Err(invalid("請使用不同於詞庫快照的檔案名稱"));
    }
    Ok(())
}

fn owned_metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
            Err(invalid(format!("詞庫路徑含有連結：{}", path.display())))
        }
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn check_owned_file(path: &Path) -> io::Result<bool> {
    let Some(metadata) = owned_metadata(path)? else {
        return Ok(false);
    };
    if !metadata.is_file() {
        return Err(invalid(format!("詞庫路徑不是檔案：{}", path.display())));
    }
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let info = file_information(&file)?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || info.nNumberOfLinks != 1 {
        return Err(invalid(format!("詞庫檔案有其他連結：{}", path.display())));
    }
    Ok(true)
}

fn file_information(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}

struct StagedFile(PathBuf);

impl StagedFile {
    fn new(user: &Path, file: &str) -> io::Result<Self> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let directory = user.join(format!(
            ".weasel-rust-dict-{}-{timestamp}",
            std::process::id()
        ));
        fs::create_dir(&directory)?;
        Ok(Self(directory.join(file)))
    }

    fn utf8_path(&self) -> io::Result<CString> {
        let text = self.0.to_str().ok_or_else(|| invalid("不是 UTF-8 路徑"))?;
        Ok(CString::new(text)?)
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_dir(self.0.parent().expect("staging directory"));
    }
}

fn invalid(message: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
