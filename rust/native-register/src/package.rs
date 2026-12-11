use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use weasel_native_protocol::{LANGID, PROFILE_NAME, TIP_CLSID, TIP_PROFILE};
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_I386,
};
use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
use windows::Win32::UI::TextServices::{
    GUID_TFCAT_TIP_KEYBOARD, GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    GUID_TFCAT_TIPCAP_UIELEMENTENABLED,
};
use windows::core::GUID;

pub(crate) const CLSID: GUID = GUID::from_u128(TIP_CLSID);
pub(crate) const PROFILE: GUID = GUID::from_u128(TIP_PROFILE);
pub(crate) const PACKAGE_NAME: &str = "WeaselRustLab";
pub(crate) const PACKAGE_ID: &str = "weasel-rust-registration-v1";
pub(crate) const OWNER_VALUE: &str = "WeaselRustPackage";
pub(crate) const SERVER_KEY: &str = "InprocServer32";
pub(crate) const THREADING_MODEL: &str = "Apartment";
pub(crate) const DEFAULT_ENABLED: bool = false;
pub(crate) const CATEGORIES: [(&str, GUID); 4] = [
    ("keyboard", GUID_TFCAT_TIP_KEYBOARD),
    ("UI element support", GUID_TFCAT_TIPCAP_UIELEMENTENABLED),
    ("System Tray support", GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT),
    // Without it TSF skips the TIP in apps on the Windows App SDK input stack, such as Aside.
    ("immersive support", GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT),
];

pub(crate) struct Dll {
    pub architecture: &'static str,
    pub bits: u8,
    machine: u16,
    pe_magic: u16,
    pub path: PathBuf,
}

pub(crate) struct Package {
    pub root: PathBuf,
    pub dlls: [Dll; 2],
}

impl Package {
    pub fn read(root: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let mut process = IMAGE_FILE_MACHINE::default();
        let mut native = IMAGE_FILE_MACHINE::default();
        unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native))? };
        if native != IMAGE_FILE_MACHINE_AMD64 {
            return Err("the x64/x86 registration package requires native x64 Windows".into());
        }

        if !root.is_absolute()
            || !matches!(root.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
            || root.components().any(|part| part == Component::ParentDir)
        {
            return Err("package directory must be an absolute drive path without '..'".into());
        }
        // Check each ancestor before resolving paths so a package cannot redirect a lookup.
        let ancestors: Vec<_> = root.ancestors().filter(|path| path.has_root()).collect();
        for ancestor in ancestors.into_iter().rev() {
            if !unlinked_metadata(ancestor)?.is_dir() {
                return Err(format!("not a directory: {}", ancestor.display()).into());
            }
        }
        let root = fs::canonicalize(root)?;
        let root = match root.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::VerbatimDisk(drive) => {
                    let mut resolved = PathBuf::from(format!("{}:\\", char::from(drive)));
                    resolved.extend(root.components().skip(2));
                    resolved
                }
                _ => return Err("package must resolve to a local drive path".into()),
            },
            _ => return Err("package must resolve to a local drive path".into()),
        };
        let marker = root.join(".weasel-rust-registration");
        if !unlinked_metadata(&marker)?.is_file() || fs::read(&marker)? != PACKAGE_ID.as_bytes() {
            return Err(format!("incorrect package marker: {}", marker.display()).into());
        }

        let dlls = [
            ("x64", 64, IMAGE_FILE_MACHINE_AMD64.0, 0x20b),
            ("x86", 32, IMAGE_FILE_MACHINE_I386.0, 0x10b),
        ]
        .map(|(architecture, bits, machine, pe_magic)| Dll {
            architecture,
            bits,
            machine,
            pe_magic,
            path: root.join(architecture).join("weasel_rust_tip.dll"),
        });
        for dll in &dlls {
            if !unlinked_metadata(&root.join(dll.architecture))?.is_dir()
                || !unlinked_metadata(&dll.path)?.is_file()
            {
                return Err(format!("expected a regular TIP DLL: {}", dll.path.display()).into());
            }
            dll.validate_pe()?;
        }
        Ok(Self { root, dlls })
    }

    pub fn plan(&self) {
        println!("Read-only registration plan for {}", self.root.display());
        println!("Registration is machine-wide. Use a disposable x64 Windows VM.");
        println!("Write commands require the package at native Program Files\\{PACKAGE_NAME}.");
        let class = com_key();
        for dll in &self.dlls {
            println!("HKLM Registry{} {class}\\{SERVER_KEY}", dll.bits);
            println!("  (Default) = {}", dll.path.display());
            println!("  ThreadingModel = {THREADING_MODEL}");
        }
        println!("HKLM in both views: {class}\\{OWNER_VALUE} = {PACKAGE_ID}");
        println!(
            "TSF RegisterProfile: CLSID {{{CLSID:?}}}, profile {{{PROFILE:?}}}, LANGID 0x{LANGID:04X}"
        );
        println!(
            "  Name = {PROFILE_NAME}; enabled by default = {DEFAULT_ENABLED}; flags = 0; substitute HKL = none"
        );
        println!("  Icon source = {}, index 0", self.dlls[0].path.display());
        for (name, category) in CATEGORIES {
            println!("TSF RegisterCategory: {name} {{{category:?}}}");
        }
        println!("Removal uses the exact profile, categories, and two owned COM keys.");
        println!("No activation, default selection, startup, server, or data operations.");
    }
}

impl Dll {
    fn validate_pe(&self) -> io::Result<()> {
        const IMAGE_FILE_DLL: u16 = 0x2000;
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "expected {} PE DLL: {}",
                    self.architecture,
                    self.path.display()
                ),
            )
        };
        let mut file = File::open(&self.path)?;
        let mut dos = [0; 64];
        file.read_exact(&mut dos)?;
        let pe_start = u32::from_le_bytes(dos[60..64].try_into().unwrap());
        if dos[..2] != *b"MZ" || pe_start < 64 {
            return Err(invalid());
        }
        file.seek(SeekFrom::Start(pe_start.into()))?;
        let mut pe = [0; 26];
        file.read_exact(&mut pe)?;
        let read_u16 = |offset| u16::from_le_bytes([pe[offset], pe[offset + 1]]);
        let optional_len = read_u16(20);
        if pe[..4] != *b"PE\0\0"
            || read_u16(4) != self.machine
            || read_u16(22) & IMAGE_FILE_DLL == 0
            || optional_len < 2
            || read_u16(24) != self.pe_magic
            || file.metadata()?.len() < u64::from(pe_start) + 24 + u64::from(optional_len)
        {
            return Err(invalid());
        }
        Ok(())
    }
}

pub(crate) fn com_key() -> String {
    format!(r"SOFTWARE\Classes\CLSID\{{{CLSID:?}}}")
}

fn unlinked_metadata(path: &Path) -> io::Result<Metadata> {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("reparse point: {}", path.display()),
        ));
    }
    Ok(metadata)
}
