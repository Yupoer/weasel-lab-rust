// RIME Developers, BSD-3-Clause. ABI from librime v1.17.0, src/rime_api.h.

use std::ffi::{c_char, c_void};
use std::io;
use std::ptr;

pub(crate) type SessionId = usize;
type Notification = unsafe extern "C" fn(*mut c_void, SessionId, *const c_char, *const c_char);

#[repr(C)]
pub(crate) struct Traits {
    pub data_size: i32,
    pub shared_data_dir: *const c_char,
    pub user_data_dir: *const c_char,
    pub distribution_name: *const c_char,
    pub distribution_code_name: *const c_char,
    pub distribution_version: *const c_char,
    pub app_name: *const c_char,
    pub modules: *const *const c_char,
    pub min_log_level: i32,
    pub log_dir: *const c_char,
    pub prebuilt_data_dir: *const c_char,
    pub staging_dir: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Composition {
    pub length: i32,
    pub cursor_pos: i32,
    pub sel_start: i32,
    pub sel_end: i32,
    pub preedit: *const c_char,
}

#[repr(C)]
pub(crate) struct Candidate {
    pub text: *const c_char,
    pub comment: *const c_char,
    pub reserved: *mut c_void,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Menu {
    pub page_size: i32,
    pub page_no: i32,
    pub is_last_page: i32,
    pub highlighted_candidate_index: i32,
    pub num_candidates: i32,
    pub candidates: *const Candidate,
    pub select_keys: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Context {
    pub data_size: i32,
    pub composition: Composition,
    pub menu: Menu,
    pub commit_text_preview: *const c_char,
    pub select_labels: *const *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Commit {
    pub data_size: i32,
    pub text: *const c_char,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Config {
    pub ptr: *mut c_void,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct ConfigIterator {
    pub list: *mut c_void,
    pub map: *mut c_void,
    pub index: i32,
    pub key: *const c_char,
    pub path: *const c_char,
}

#[repr(C)]
pub(crate) struct Module {
    pub data_size: i32,
    module_name: *const c_char,
    initialize: Option<unsafe extern "C" fn()>,
    finalize: Option<unsafe extern "C" fn()>,
    pub get_api: Option<unsafe extern "C" fn() -> *const c_void>,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct SchemaList {
    pub size: usize,
    pub list: *const SchemaListItem,
}

#[repr(C)]
pub(crate) struct SchemaListItem {
    pub schema_id: *const c_char,
    pub name: *const c_char,
    pub reserved: *mut c_void,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct UserDictIterator {
    ptr: *mut c_void,
    index: usize,
}

pub(crate) const fn data_size<T>() -> i32 {
    (size_of::<T>() - size_of::<i32>()) as i32
}

type Slot = unsafe extern "C" fn() -> *const c_void;

// Slots are in upstream RimeApi order. Check the versioned prefix before
// fetching any slots, then require non-null pointers for the calls we use.
macro_rules! api {
    ($api:ident, $table:ident, $len:literal; $($idx:literal => fn $name:ident($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[repr(C)]
        pub(crate) struct $table {
            data_size: i32,
            slots: [Option<Slot>; $len],
        }

        pub(crate) struct $api {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl $api {
            pub(crate) unsafe fn bind(table: *const $table) -> io::Result<Self> {
                let Some(available) = (unsafe { table.cast::<i32>().as_ref() }) else {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "missing librime API table"));
                };
                if *available < data_size::<$table>() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "librime API table is too short"));
                }
                let slots = unsafe { &*ptr::addr_of!((*table).slots) };
                Ok(Self {
                    $($name: unsafe {
                        std::mem::transmute::<Slot, unsafe extern "C" fn($($arg),*) $(-> $ret)?> (
                            slots[$idx].ok_or_else(|| io::Error::new(
                                io::ErrorKind::InvalidData,
                                concat!("librime is missing ", stringify!($name)),
                            ))?
                        )
                    },)*
                })
            }
        }
    };
}

api! {
    Api, Table, 98;
    0 => fn setup(*mut Traits);
    1 => fn set_notification_handler(Option<Notification>, *mut c_void);
    2 => fn initialize(*mut Traits);
    3 => fn finalize();
    6 => fn join_maintenance_thread();
    7 => fn deployer_initialize(*mut Traits);
    9 => fn deploy() -> i32;
    10 => fn deploy_schema(*const c_char) -> i32;
    11 => fn deploy_config_file(*const c_char, *const c_char) -> i32;
    12 => fn sync_user_data() -> i32;
    13 => fn create_session() -> SessionId;
    15 => fn destroy_session(SessionId) -> i32;
    18 => fn process_key(SessionId, i32, i32) -> i32;
    19 => fn commit_composition(SessionId) -> i32;
    20 => fn clear_composition(SessionId);
    21 => fn get_commit(SessionId, *mut Commit) -> i32;
    22 => fn free_commit(*mut Commit) -> i32;
    23 => fn get_context(SessionId, *mut Context) -> i32;
    24 => fn free_context(*mut Context) -> i32;
    27 => fn set_option(SessionId, *const c_char, i32);
    28 => fn get_option(SessionId, *const c_char) -> i32;
    29 => fn set_property(SessionId, *const c_char, *const c_char);
    33 => fn get_current_schema(SessionId, *mut c_char, usize) -> i32;
    34 => fn select_schema(SessionId, *const c_char) -> i32;
    35 => fn schema_open(*const c_char, *mut Config) -> i32;
    36 => fn config_open(*const c_char, *mut Config) -> i32;
    37 => fn config_close(*mut Config) -> i32;
    38 => fn config_get_bool(*mut Config, *const c_char, *mut i32) -> i32;
    44 => fn config_begin_map(*mut ConfigIterator, *mut Config, *const c_char) -> i32;
    45 => fn config_next(*mut ConfigIterator) -> i32;
    46 => fn config_end(*mut ConfigIterator);
    49 => fn find_module(*const c_char) -> *const Module;
    50 => fn run_task(*const c_char) -> i32;
    55 => fn get_user_data_sync_dir(*mut c_char, usize);
    56 => fn config_init(*mut Config) -> i32;
    57 => fn config_load_string(*mut Config, *const c_char) -> i32;
    68 => fn config_begin_list(*mut ConfigIterator, *mut Config, *const c_char) -> i32;
    42 => fn config_get_cstring(*mut Config, *const c_char) -> *const c_char;
    72 => fn get_version() -> *const c_char;
    74 => fn select_candidate_on_current_page(SessionId, usize) -> i32;
    94 => fn get_sync_dir_s(*mut c_char, usize);
    97 => fn change_page(SessionId, i32) -> i32;
}

// RimeLeversApi, include/rime_levers_api.h.
api! {
    LeversApi, LeversTable, 31;
    0 => fn custom_settings_init(*const c_char, *const c_char) -> *mut c_void;
    1 => fn custom_settings_destroy(*mut c_void);
    2 => fn load_settings(*mut c_void) -> i32;
    3 => fn save_settings(*mut c_void) -> i32;
    4 => fn customize_bool(*mut c_void, *const c_char, i32) -> i32;
    7 => fn customize_string(*mut c_void, *const c_char, *const c_char) -> i32;
    11 => fn switcher_settings_init() -> *mut c_void;
    12 => fn get_available_schema_list(*mut c_void, *mut SchemaList) -> i32;
    13 => fn get_selected_schema_list(*mut c_void, *mut SchemaList) -> i32;
    14 => fn schema_list_destroy(*mut SchemaList);
    18 => fn get_schema_author(*mut c_void) -> *const c_char;
    19 => fn get_schema_description(*mut c_void) -> *const c_char;
    21 => fn select_schemas(*mut c_void, *const *const c_char, i32) -> i32;
    22 => fn get_hotkeys(*mut c_void) -> *const c_char;
    24 => fn user_dict_iterator_init(*mut UserDictIterator) -> i32;
    25 => fn user_dict_iterator_destroy(*mut UserDictIterator);
    26 => fn next_user_dict(*mut UserDictIterator) -> *const c_char;
    27 => fn backup_user_dict(*const c_char) -> i32;
    28 => fn restore_user_dict(*const c_char) -> i32;
    29 => fn export_user_dict(*const c_char, *const c_char) -> i32;
    30 => fn import_user_dict(*const c_char, *const c_char) -> i32;
}
