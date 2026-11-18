use std::fs::{self, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_READ, FILE_WRITE_ATTRIBUTES,
};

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
