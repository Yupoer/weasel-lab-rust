use crate::package::{
    CATEGORIES, CLSID, DEFAULT_ENABLED, OWNER_VALUE, PACKAGE_ID, PACKAGE_NAME, PROFILE, Package,
    SERVER_KEY, THREADING_MODEL, com_key,
};
use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use weasel_native_protocol::{LANGID, PROFILE_NAME};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFilesX64, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    ITfCategoryMgr, ITfInputProcessorProfileMgr, ITfInputProcessorProfiles,
    TF_INPUTPROCESSORPROFILE, TF_IPP_CAPS_SYSTRAYSUPPORT, TF_PROFILETYPE_INPUTPROCESSOR,
};
use windows::core::Interface;
use winreg::RegKey;
use winreg::enums::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, KEY_WRITE,
    REG_CREATED_NEW_KEY,
};
use winreg::types::ToRegValue;

pub(crate) enum Action {
    Register,
    Unregister,
    SetTraySupport(bool),
}

const VIEWS: [u32; 2] = [KEY_WOW64_64KEY, KEY_WOW64_32KEY];

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub(crate) fn change(action: Action) -> Result<(), Box<dyn std::error::Error>> {
    let root = unsafe {
        let value = SHGetKnownFolderPath(&FOLDERID_ProgramFilesX64, KF_FLAG_DEFAULT, None)?;
        let path = PathBuf::from(OsString::from_wide(value.as_wide()));
        CoTaskMemFree(Some(value.0.cast::<c_void>()));
        path.join(PACKAGE_NAME)
    };
    let package = Package::read(&root)?;
    let class = com_key();
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    if matches!(action, Action::Register) {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        for hive in [&machine, &user] {
            for view in VIEWS {
                require_absent(hive, &class, view)?;
            }
            require_absent(
                hive,
                &format!(r"SOFTWARE\Microsoft\CTF\TIP\{{{CLSID:?}}}"),
                KEY_WOW64_64KEY,
            )?;
        }
    } else {
        // Validate both views before changing either one or calling TSF.
        for (dll, view) in package.dlls.iter().zip(VIEWS) {
            let key = machine.open_subkey_with_flags(&class, KEY_READ | view)?;
            let server = key.open_subkey_with_flags(SERVER_KEY, KEY_READ | view)?;
            let class_info = key.query_info()?;
            let server_info = server.query_info()?;
            if class_info.values != 1
                || class_info.sub_keys != 1
                || key.get_raw_value(OWNER_VALUE)? != PACKAGE_ID.to_reg_value()
                || server_info.sub_keys != 0
                || server_info.values != 2
                || server.get_raw_value("")? != dll.path.as_os_str().to_reg_value()
                || server.get_raw_value("ThreadingModel")? != THREADING_MODEL.to_reg_value()
            {
                return Err(
                    format!("Registry{} COM entry does not match this package", dll.bits).into(),
                );
            }
        }
    }

    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let _apartment = Apartment;
    let categories: ITfCategoryMgr = unsafe {
        CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)
            .map_err(|error| format!("CoCreateInstance (CategoryMgr): {error}"))?
    };

    match action {
        Action::Register => {
            let profiles: ITfInputProcessorProfileMgr = unsafe {
                CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
                    .map_err(|error| format!("CoCreateInstance (InputProcessorProfiles): {error}"))?
            };
            for (dll, view) in package.dlls.iter().zip(VIEWS) {
                let (key, disposition) =
                    machine.create_subkey_with_flags(&class, KEY_WRITE | view)?;
                if disposition != REG_CREATED_NEW_KEY {
                    return Err(format!("Registry{} COM key already exists", dll.bits).into());
                }
                key.set_value(OWNER_VALUE, &PACKAGE_ID)?;
                let (server, _) = key.create_subkey_with_flags(SERVER_KEY, KEY_WRITE | view)?;
                server.set_value("", &dll.path.as_os_str())?;
                server.set_value("ThreadingModel", &THREADING_MODEL)?;
            }
            let description: Vec<_> = PROFILE_NAME.encode_utf16().chain([0]).collect();
            let icon: Vec<_> = package.dlls[0]
                .path
                .as_os_str()
                .encode_wide()
                .chain([0])
                .collect();
            unsafe {
                profiles
                    .RegisterProfile(
                        &CLSID,
                        LANGID,
                        &PROFILE,
                        &description[..description.len() - 1],
                        &icon[..icon.len() - 1],
                        0,
                        HKL::default(),
                        0,
                        DEFAULT_ENABLED,
                        0,
                    )
                    .map_err(|error| format!("RegisterProfile: {error}"))?;
                for (name, category) in CATEGORIES {
                    categories
                        .RegisterCategory(&CLSID, &category, &CLSID)
                        .map_err(|error| format!("RegisterCategory ({name}): {error}"))?;
                }
            }
            println!("Registered {PROFILE_NAME} without enabling it.");
        }
        Action::Unregister => {
            let profiles: ITfInputProcessorProfileMgr = unsafe {
                CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
                    .map_err(|error| format!("CoCreateInstance (InputProcessorProfiles): {error}"))?
            };
            let legacy_profiles: ITfInputProcessorProfiles = profiles.cast()?;
            if unsafe { legacy_profiles.IsEnabledLanguageProfile(&CLSID, LANGID, &PROFILE)? }
                .as_bool()
            {
                return Err("remove the Rust keyboard from the VM test account in Settings before unregistering".into());
            }
            unsafe {
                for (name, category) in CATEGORIES {
                    categories
                        .UnregisterCategory(&CLSID, &category, &CLSID)
                        .map_err(|error| format!("UnregisterCategory ({name}): {error}"))?;
                }
                profiles
                    .UnregisterProfile(&CLSID, LANGID, &PROFILE, 0)
                    .map_err(|error| format!("UnregisterProfile: {error}"))?;
            }
            for view in VIEWS {
                machine.delete_subkey_with_flags(format!("{class}\\{SERVER_KEY}"), view)?;
                machine.delete_subkey_with_flags(&class, view)?;
            }
            // Register refuses while this key exists in either hive, so a reinstall needs it gone.
            // TSF may leave an empty one (or Windows a per-user one) behind.
            let tip = format!(r"SOFTWARE\Microsoft\CTF\TIP\{{{CLSID:?}}}");
            for hive in [&machine, &RegKey::predef(HKEY_CURRENT_USER)] {
                match hive.delete_subkey_all(&tip) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                    result => result?,
                }
            }
            println!("Unregistered {PROFILE_NAME}. Package files and Rime data remain in place.");
        }
        Action::SetTraySupport(true) => {
            // Confirm the machine TIP key exists without querying per-user TSF profiles, which
            // fails with E_FAIL when the silent updater runs as SYSTEM in Session 0.
            machine.open_subkey_with_flags(
                format!(r"SOFTWARE\Microsoft\CTF\TIP\{{{CLSID:?}}}"),
                KEY_READ | KEY_WOW64_64KEY,
            )?;
            unsafe {
                // Every update re-registers all categories, so ones added since the
                // install reach existing machines too.
                for (name, category) in CATEGORIES {
                    categories
                        .RegisterCategory(&CLSID, &category, &CLSID)
                        .map_err(|error| format!("RegisterCategory ({name}): {error}"))?;
                }
            }
            println!("System Tray support for {PROFILE_NAME}: true");
        }
        Action::SetTraySupport(false) => {
            let profiles: ITfInputProcessorProfileMgr = unsafe {
                CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)
                    .map_err(|error| format!("CoCreateInstance (InputProcessorProfiles): {error}"))?
            };
            let mut profile = TF_INPUTPROCESSORPROFILE::default();
            unsafe {
                profiles
                    .GetProfile(
                        TF_PROFILETYPE_INPUTPROCESSOR,
                        LANGID,
                        &CLSID,
                        &PROFILE,
                        HKL::default(),
                        &mut profile,
                    )
                    .map_err(|error| format!("GetProfile: {error}"))?;
                let already_enabled = profile.dwCaps & TF_IPP_CAPS_SYSTRAYSUPPORT != 0;
                let category = &GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT;
                if already_enabled {
                    categories.UnregisterCategory(&CLSID, category, &CLSID)?;
                }
            }
            println!("System Tray support for {PROFILE_NAME}: false");
        }
    }
    Ok(())
}

fn require_absent(hive: &RegKey, key: &str, view: u32) -> io::Result<()> {
    match hive.open_subkey_with_flags(key, KEY_READ | view) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("registration already exists: {key}"),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
