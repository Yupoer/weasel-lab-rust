use crate::{Engine, ffi, read_text};
use std::ffi::{CStr, c_char};
use std::io;
use std::path::PathBuf;
use std::ptr;

pub struct Dictionaries<'a> {
    engine: &'a Engine,
    api: ffi::LeversApi,
}

impl Engine {
    pub fn dictionaries(&self) -> io::Result<Dictionaries<'_>> {
        Ok(Dictionaries {
            engine: self,
            api: self.levers()?,
        })
    }
}

impl Dictionaries<'_> {
    pub fn names(&self) -> io::Result<Vec<String>> {
        let mut iter = UserDictionaries {
            api: &self.api,
            raw: ffi::UserDictIterator::default(),
        };
        if unsafe { (self.api.user_dict_iterator_init)(&mut iter.raw) } == 0 {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        loop {
            let name = unsafe { (self.api.next_user_dict)(&mut iter.raw) };
            if name.is_null() {
                return Ok(names);
            }
            names.push(unsafe { read_text(name) }?.to_owned());
        }
    }

    /// Load the deployment ID and sync directory before running dictionary tools.
    /// This may update the Rust profile's installation.yaml.
    pub fn load_installation(&self) -> io::Result<()> {
        unsafe { (self.engine.api.deployer_initialize)(ptr::null_mut()) };
        if unsafe { (self.engine.api.run_task)(c"installation_update".as_ptr()) } == 0 {
            return Err(io::Error::other(
                "librime could not load installation information",
            ));
        }
        Ok(())
    }

    pub fn sync_directories(&self) -> io::Result<(PathBuf, PathBuf)> {
        Ok((
            native_path(self.engine.api.get_sync_dir_s)?,
            native_path(self.engine.api.get_user_data_sync_dir)?,
        ))
    }

    /// Close input sessions before calling the database operations.
    pub fn backup(&self, name: &CStr) -> io::Result<()> {
        if unsafe { (self.api.backup_user_dict)(name.as_ptr()) } == 0 {
            return Err(io::Error::other("librime could not back up the dictionary"));
        }
        Ok(())
    }

    /// librime selects the destination from the snapshot's embedded dictionary name.
    pub fn restore(&self, file: &CStr) -> io::Result<()> {
        if unsafe { (self.api.restore_user_dict)(file.as_ptr()) } == 0 {
            return Err(io::Error::other("librime could not merge the snapshot"));
        }
        Ok(())
    }

    pub fn export(&self, name: &CStr, file: &CStr) -> io::Result<u32> {
        let entries = unsafe { (self.api.export_user_dict)(name.as_ptr(), file.as_ptr()) };
        u32::try_from(entries)
            .map_err(|_| io::Error::other("librime could not export the dictionary"))
    }

    pub fn import(&self, name: &CStr, file: &CStr) -> io::Result<u32> {
        let entries = unsafe { (self.api.import_user_dict)(name.as_ptr(), file.as_ptr()) };
        u32::try_from(entries)
            .map_err(|_| io::Error::other("librime could not import the text table"))
    }
}

struct UserDictionaries<'a> {
    api: &'a ffi::LeversApi,
    raw: ffi::UserDictIterator,
}

impl Drop for UserDictionaries<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.user_dict_iterator_destroy)(&mut self.raw) };
    }
}

fn native_path(get: unsafe extern "C" fn(*mut c_char, usize)) -> io::Result<PathBuf> {
    // Unlike levers' input paths, these getters use std::filesystem::path::string().
    let mut narrow = [0u8; 32_768];
    unsafe { get(narrow.as_mut_ptr().cast(), narrow.len()) };
    let value = CStr::from_bytes_until_nul(&narrow)
        .map_err(|_| io::Error::other("librime returned an oversized sync path"))?;
    let mut wide = [0u16; 32_768];
    let count = unsafe {
        MultiByteToWideChar(
            0, // CP_ACP
            0,
            value.as_ptr(),
            value.to_bytes_with_nul().len() as i32,
            wide.as_mut_ptr(),
            wide.len() as i32,
        )
    };
    if count == 0 {
        return Err(io::Error::last_os_error());
    }
    use std::os::windows::ffi::OsStringExt;
    Ok(std::ffi::OsString::from_wide(&wide[..count as usize - 1]).into())
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        code_page: u32,
        flags: u32,
        input: *const c_char,
        bytes: i32,
        output: *mut u16,
        capacity: i32,
    ) -> i32;
}
