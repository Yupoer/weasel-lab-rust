#![cfg(windows)]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod deploy;
pub mod dictionary;
mod ffi;
pub mod settings;

use std::ffi::{CStr, CString, c_char, c_void};
use std::io;
use std::num::NonZeroUsize;
use std::ops::Range;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy)]
pub enum DataMode {
    AlreadyDeployed,
    Deploy,
}

pub struct Engine {
    api: ffi::Api,
    _dll: Library,
    _lease: EngineLease,
}

impl Engine {
    fn levers(&self) -> io::Result<ffi::LeversApi> {
        let module = unsafe { (self.api.find_module)(c"levers".as_ptr()) };
        if module.is_null() || unsafe { (*module).data_size } < ffi::data_size::<ffi::Module>() {
            return Err(io::Error::other("librime levers module is unavailable"));
        }
        let get_api = unsafe { (*module).get_api }
            .ok_or_else(|| io::Error::other("missing librime levers API"))?;
        unsafe { ffi::LeversApi::bind(get_api().cast()) }
    }

    /// Opens librime with explicit shared and user directories. `Deploy` updates
    /// dictionary and schema files in the user directory before accepting keys.
    ///
    /// # Safety
    /// `dll` must be a trusted librime DLL with the v1.17 C ABI. The caller must
    /// keep other code in this process from initializing librime independently.
    pub unsafe fn open(
        dll: &Path,
        shared_data: &Path,
        user_data: &Path,
        mode: DataMode,
    ) -> io::Result<Self> {
        let shared = data_path(shared_data)?;
        let user = data_path(user_data)?;
        let lease = EngineLease::acquire()?;
        let library = Library::load(dll)?;
        let api = unsafe { ffi::Api::bind((library.get_api()?)())? };
        let version = unsafe { read_text((api.get_version)())? };
        if version != "1.17.0" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("librime 1.17.0 is required; supplied DLL is {version}"),
            ));
        }
        let mut traits = ffi::Traits {
            data_size: ffi::data_size::<ffi::Traits>(),
            shared_data_dir: shared.as_ptr(),
            user_data_dir: user.as_ptr(),
            distribution_name: c"Weasel Rust".as_ptr(),
            distribution_code_name: c"weasel-rust".as_ptr(),
            distribution_version: c"0.1.0".as_ptr(),
            app_name: c"rime.weasel-rust".as_ptr(),
            modules: ptr::null(),
            min_log_level: 1,
            log_dir: c"".as_ptr(),
            prebuilt_data_dir: ptr::null(),
            staging_dir: ptr::null(),
        };
        let engine = Self {
            api,
            _dll: library,
            _lease: lease,
        };
        unsafe {
            (engine.api.setup)(&mut traits);
            if matches!(mode, DataMode::Deploy) {
                (engine.api.deployer_initialize)(ptr::null_mut());
                if (engine.api.deploy)() == 0 {
                    return Err(io::Error::other(
                        "librime could not deploy the supplied data",
                    ));
                }
            }
            (engine.api.initialize)(ptr::null_mut());
        }
        Ok(engine)
    }

    pub fn version(&self) -> io::Result<&str> {
        unsafe { read_text((self.api.get_version)()) }
    }

    pub fn create_session(&self) -> io::Result<Session<'_>> {
        let id = NonZeroUsize::new(unsafe { (self.api.create_session)() })
            .ok_or_else(|| io::Error::other("librime could not create a session"))?;
        Ok(Session { engine: self, id })
    }

    pub fn deploy_config_file(&self, file: &CStr, version_key: &CStr) -> bool {
        unsafe {
            (self.api.deployer_initialize)(ptr::null_mut());
            (self.api.deploy_config_file)(file.as_ptr(), version_key.as_ptr()) != 0
        }
    }

    /// Compiles one schema and its dictionary, as a full deploy would, without the others.
    pub fn deploy_schema(&self, schema_file: &CStr) -> bool {
        unsafe {
            (self.api.deployer_initialize)(ptr::null_mut());
            (self.api.deploy_schema)(schema_file.as_ptr()) != 0
        }
    }

    pub fn run_task(&self, task: &CStr) -> bool {
        unsafe {
            (self.api.deployer_initialize)(ptr::null_mut());
            (self.api.run_task)(task.as_ptr()) != 0
        }
    }

    pub fn redeploy(&self) -> io::Result<()> {
        unsafe {
            (self.api.deployer_initialize)(ptr::null_mut());
            if (self.api.deploy)() == 0 {
                return Err(io::Error::other(
                    "librime could not deploy the supplied data",
                ));
            }
        }
        Ok(())
    }

    pub fn sync_user_data(&self) -> io::Result<()> {
        unsafe extern "C" fn completed(
            state: *mut c_void,
            _: ffi::SessionId,
            kind: *const c_char,
            value: *const c_char,
        ) {
            if unsafe { CStr::from_ptr(kind) } == c"deploy"
                && unsafe { CStr::from_ptr(value) } == c"success"
            {
                unsafe { &*state.cast::<AtomicBool>() }.store(true, Ordering::Release);
            }
        }
        let succeeded = AtomicBool::new(false);
        let started = unsafe {
            // The maintenance thread is joined before releasing the callback's state.
            (self.api.set_notification_handler)(
                Some(completed),
                ptr::from_ref(&succeeded).cast_mut().cast(),
            );
            let started = (self.api.sync_user_data)() != 0;
            (self.api.join_maintenance_thread)();
            (self.api.set_notification_handler)(None, ptr::null_mut());
            started
        };
        if !started || !succeeded.load(Ordering::Acquire) {
            return Err(io::Error::other("librime could not finish user data sync"));
        }
        Ok(())
    }

    pub fn open_config(&self, id: &CStr) -> Option<Config<'_>> {
        let mut raw = ffi::Config::default();
        if unsafe { (self.api.config_open)(id.as_ptr(), &mut raw) } == 0 {
            return None;
        }
        Some(Config { engine: self, raw })
    }

    /// The deployed configuration of a schema.
    pub fn schema_config(&self, id: &CStr) -> Option<Config<'_>> {
        let mut raw = ffi::Config::default();
        if unsafe { (self.api.schema_open)(id.as_ptr(), &mut raw) } == 0 {
            return None;
        }
        Some(Config { engine: self, raw })
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe { (self.api.finalize)() };
    }
}

pub struct Config<'a> {
    engine: &'a Engine,
    raw: ffi::Config,
}

impl Config<'_> {
    pub fn get_bool(&mut self, key: &CStr) -> Option<bool> {
        let mut value = 0;
        let found =
            unsafe { (self.engine.api.config_get_bool)(&mut self.raw, key.as_ptr(), &mut value) };
        (found != 0).then_some(value != 0)
    }

    pub fn get_string(&mut self, key: &CStr) -> Option<String> {
        let value = unsafe { (self.engine.api.config_get_cstring)(&mut self.raw, key.as_ptr()) };
        unsafe { read_text(value) }.ok().map(str::to_owned)
    }
}

impl Drop for Config<'_> {
    fn drop(&mut self) {
        unsafe { (self.engine.api.config_close)(&mut self.raw) };
    }
}

#[derive(Clone, Copy)]
pub struct KeyEvent {
    /// X11 keysym expected by librime, after mapping the Windows virtual key.
    pub keysym: i32,
    pub modifiers: i32,
}

impl KeyEvent {
    pub const SHIFT: i32 = 1;
    pub const CONTROL: i32 = 1 << 2;
    pub const RELEASE: i32 = 1 << 30;
}

pub struct Session<'a> {
    engine: &'a Engine,
    id: NonZeroUsize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Composition {
    pub preedit: String,
    /// Byte offsets in the UTF-8 preedit string.
    pub caret: usize,
    pub selection: Range<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Candidate {
    pub label: String,
    pub text: String,
    pub comment: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CandidatePage {
    pub number: usize,
    pub highlight: usize,
    pub is_last: bool,
    pub candidates: Vec<Candidate>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub composition: Option<Composition>,
    pub page: Option<CandidatePage>,
}

impl Session<'_> {
    pub fn set_property(&mut self, name: &CStr, value: &CStr) {
        unsafe { (self.engine.api.set_property)(self.id.get(), name.as_ptr(), value.as_ptr()) };
    }

    pub fn set_option(&mut self, name: &CStr, value: bool) {
        unsafe { (self.engine.api.set_option)(self.id.get(), name.as_ptr(), i32::from(value)) };
    }

    pub fn select_schema(&mut self, id: &CStr) -> bool {
        unsafe { (self.engine.api.select_schema)(self.id.get(), id.as_ptr()) != 0 }
    }

    pub fn schema_id<'a>(&self, buffer: &'a mut [u8; 128]) -> Option<&'a CStr> {
        let found = unsafe {
            (self.engine.api.get_current_schema)(
                self.id.get(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
            )
        };
        (found != 0)
            .then(|| CStr::from_bytes_until_nul(buffer).ok())
            .flatten()
    }

    pub fn schema_config(&self, id: &CStr) -> Option<Config<'_>> {
        self.engine.schema_config(id)
    }

    pub fn is_ascii(&self) -> bool {
        unsafe { (self.engine.api.get_option)(self.id.get(), c"ascii_mode".as_ptr()) != 0 }
    }

    /// A handled key belongs to the IME. The caller forwards other keys to the host.
    pub fn process_key(&mut self, key: KeyEvent) -> bool {
        unsafe { (self.engine.api.process_key)(self.id.get(), key.keysym, key.modifiers) != 0 }
    }

    pub fn clear(&mut self) {
        unsafe { (self.engine.api.clear_composition)(self.id.get()) };
    }

    pub fn commit_composition(&mut self) -> bool {
        unsafe { (self.engine.api.commit_composition)(self.id.get()) != 0 }
    }

    pub fn select_candidate(&mut self, page_index: usize) -> bool {
        unsafe {
            (self.engine.api.select_candidate_on_current_page)(self.id.get(), page_index) != 0
        }
    }

    pub fn change_page(&mut self, backward: bool) -> bool {
        unsafe { (self.engine.api.change_page)(self.id.get(), i32::from(backward)) != 0 }
    }

    pub fn take_commit(&mut self) -> io::Result<Option<String>> {
        let api = &self.engine.api;
        let mut raw = ffi::Commit {
            data_size: ffi::data_size::<ffi::Commit>(),
            ..Default::default()
        };
        if unsafe { (api.get_commit)(self.id.get(), &mut raw) } == 0 {
            return Ok(None);
        }
        let commit = unsafe { read_text(raw.text) }.map(|text| Some(text.to_owned()));
        unsafe { (api.free_commit)(&mut raw) };
        commit
    }

    pub fn snapshot(&self) -> io::Result<Snapshot> {
        let api = &self.engine.api;
        let mut raw = ffi::Context {
            data_size: ffi::data_size::<ffi::Context>(),
            ..Default::default()
        };
        if unsafe { (api.get_context)(self.id.get(), &mut raw) } == 0 {
            return Err(io::Error::other("librime could not read the session"));
        }
        let snapshot = unsafe { copy_context(&raw) };
        unsafe { (api.free_context)(&mut raw) };
        snapshot
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        unsafe { (self.engine.api.destroy_session)(self.id.get()) };
    }
}

// The context and its pointers come from a successful librime get_context call.
unsafe fn copy_context(raw: &ffi::Context) -> io::Result<Snapshot> {
    let native = &raw.composition;
    let composition = if native.preedit.is_null() {
        None
    } else {
        let text = unsafe { read_text(native.preedit)? };
        let caret = native.cursor_pos as usize;
        let selection = native.sel_start as usize..native.sel_end as usize;
        if !text.is_char_boundary(caret)
            || !text.is_char_boundary(selection.start)
            || !text.is_char_boundary(selection.end)
            || selection.start > selection.end
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid librime preedit offsets",
            ));
        }
        Some(Composition {
            preedit: text.to_owned(),
            caret,
            selection,
        })
    };
    let native = &raw.menu;
    let page = if native.num_candidates == 0 {
        None
    } else {
        let count = native.num_candidates as usize;
        let number = native.page_no as usize;
        let highlight = native.highlighted_candidate_index as usize;
        if count > isize::MAX as usize / size_of::<ffi::Candidate>()
            || native.page_size <= 0
            || count > native.page_size as usize
            || native.candidates.is_null()
            || native.page_no < 0
            || highlight >= count
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid librime candidate page",
            ));
        }
        // Context owns this array until free_context, after the copy.
        let labels = if raw.select_labels.is_null() {
            None
        } else {
            // librime allocates page_size entries whenever select_labels is present.
            Some(unsafe { std::slice::from_raw_parts(raw.select_labels, count) })
        };
        let mut keys = if native.select_keys.is_null() {
            "".chars()
        } else {
            unsafe { read_text(native.select_keys)? }.chars()
        };
        let candidates = unsafe { std::slice::from_raw_parts(native.candidates, count) }
            .iter()
            .enumerate()
            .map(|(index, candidate)| {
                let label = match labels {
                    Some(labels) => unsafe { read_text(labels[index])? }.to_owned(),
                    None => keys
                        .next()
                        .map_or_else(|| ((index + 1) % 10).to_string(), |key| key.to_string()),
                };
                let text = unsafe { read_text(candidate.text)? }.to_owned();
                let comment = if candidate.comment.is_null() {
                    String::new()
                } else {
                    unsafe { read_text(candidate.comment)? }.to_owned()
                };
                Ok(Candidate {
                    label,
                    text,
                    comment,
                })
            })
            .collect::<io::Result<_>>()?;
        Some(CandidatePage {
            number,
            highlight,
            is_last: native.is_last_page != 0,
            candidates,
        })
    };
    Ok(Snapshot { composition, page })
}

unsafe fn read_text<'a>(text: *const c_char) -> io::Result<&'a str> {
    if text.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing librime string",
        ));
    }
    unsafe { CStr::from_ptr(text) }
        .to_str()
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

fn data_path(path: &Path) -> io::Result<CString> {
    let text = path
        .to_str()
        .filter(|_| path.is_absolute() && path.is_dir())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("not an absolute UTF-8 directory: {}", path.display()),
            )
        })?;
    Ok(CString::new(text)?)
}

// librime holds its deployer, registry and session table in one process-wide instance.
static ENGINE_ACTIVE: AtomicBool = AtomicBool::new(false);

struct EngineLease;

impl EngineLease {
    fn acquire() -> io::Result<Self> {
        if ENGINE_ACTIVE.swap(true, Ordering::AcqRel) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "librime is already open in this process",
            ));
        }
        Ok(Self)
    }
}

impl Drop for EngineLease {
    fn drop(&mut self) {
        ENGINE_ACTIVE.store(false, Ordering::Release);
    }
}

struct Library(*mut c_void);

impl Library {
    fn load(path: &Path) -> io::Result<Self> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if !path.is_absolute() || wide.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "an absolute librime DLL path is required",
            ));
        }
        wide.push(0);
        const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x100;
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), ptr::null_mut(), flags) };
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(module))
    }

    fn get_api(&self) -> io::Result<unsafe extern "C" fn() -> *const ffi::Table> {
        let export = unsafe { GetProcAddress(self.0, c"rime_get_api".as_ptr()) }
            .ok_or_else(io::Error::last_os_error)?;
        Ok(unsafe {
            std::mem::transmute::<FarProc, unsafe extern "C" fn() -> *const ffi::Table>(export)
        })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}

type FarProc = unsafe extern "system" fn() -> isize;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> Option<FarProc>;
    fn FreeLibrary(module: *mut c_void) -> i32;
}
