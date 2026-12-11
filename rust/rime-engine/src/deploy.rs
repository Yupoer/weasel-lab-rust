//! A redeploy that compiles only what changed.
//!
//! librime's workspace deploy re-reads every dictionary source of every schema to compare
//! checksums: 1.2 s for bo_mixin even with nothing to rebuild. It also rebuilds a schema's prism
//! whenever its compiled schema file changes at all. Editing default.custom.yaml recompiles every
//! schema, if only to record the new timestamp, and rebuilt all fourteen prisms in 37 s. A prism
//! depends only on the dictionary and the schema's speller and translator settings.

use std::collections::HashSet;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::Engine;

/// Data sources written, added or removed since the last deploy.
#[derive(Default)]
pub struct Changes {
    /// Lowercase file names of the written sources.
    pub names: HashSet<String>,
    /// An entry was added to or removed from a data directory, which no file time shows.
    pub listing: bool,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && !self.listing
    }

    fn dictionary_sources(&self) -> bool {
        self.listing
            || self
                .names
                .iter()
                .any(|name| name.ends_with(".dict.yaml") || name.ends_with(".txt"))
    }

    /// Whether the schemas or the schema list could change. librime records each config source
    /// of a compiled file, such as `default.custom: 1796986411`, in its `__build_info`. Changes
    /// that reach none of them, such as to weasel.custom.yaml, need neither a deploy nor the
    /// sessions closed.
    pub fn reach_schemas(&self, build: &Path) -> io::Result<bool> {
        if self.dictionary_sources() {
            return Ok(true);
        }
        for entry in fs::read_dir(build)? {
            let name = entry?.file_name().to_string_lossy().to_lowercase();
            if name != "default.yaml" && !name.ends_with(".schema.yaml") {
                continue;
            }
            let compiled = fs::read_to_string(build.join(&name))?;
            let mut timestamps = false;
            for line in compiled.lines() {
                if line == "  timestamps:" {
                    timestamps = true;
                } else if let Some(source) = line.strip_prefix("    ").filter(|_| timestamps) {
                    let source = source.split(':').next().unwrap_or_default();
                    if self
                        .names
                        .contains(&format!("{}.yaml", source.to_lowercase()))
                    {
                        return Ok(true);
                    }
                } else if timestamps {
                    break;
                }
            }
        }
        Ok(false)
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Deployed {
    /// Schemas whose dictionary librime compiled.
    pub compiled: Vec<String>,
    /// Prisms kept by moving their schema checksum to a recompiled schema.
    pub kept: Vec<String>,
}

impl Engine {
    /// Brings the build directory up to date with `changes`, as a workspace deploy would.
    pub fn deploy_changes(
        &self,
        shared: &Path,
        user: &Path,
        changes: &Changes,
    ) -> io::Result<Deployed> {
        let build = user.join("build");
        if !self.run_task(c"installation_update")
            || !self.deploy_config_file(c"default.yaml", c"config_version")
        {
            return Err(io::Error::other("librime could not update default.yaml"));
        }
        let mut schemas = self.read_schema_ids(&build.join("default.yaml"), c"schema_list")?;
        let listed = schemas.len();
        let mut seen = HashSet::new();
        let mut deployed = Deployed::default();
        let mut index = 0;
        while let Some(id) = schemas.get(index).cloned() {
            index += 1;
            if !seen.insert(id.clone()) {
                continue;
            }
            let file_name = format!("{id}.schema.yaml");
            let Some(source) = [user, shared]
                .iter()
                .map(|root| root.join(&file_name))
                .find(|path| path.is_file())
            else {
                if index <= listed {
                    return Err(io::Error::other(format!("{file_name} is missing")));
                }
                continue;
            };
            let compiled = build.join(&file_name);
            let before = fs::read(&compiled).ok();
            self.deploy_config_file(&CString::new(file_name.as_str())?, c"schema/version");
            let after = fs::read(&compiled)?;
            let mut schema = self.parse_config(&compiled, after.clone())?;
            if index <= listed {
                // librime builds the direct dependencies of listed schemas.
                schemas.extend(schema.get_list(c"schema/dependencies")?);
            }
            let Some(dictionary) = schema.get_string(c"translator/dictionary") else {
                continue;
            };
            let prism_name = schema
                .get_string(c"translator/prism")
                .unwrap_or_else(|| dictionary.clone());
            let prism = build.join(format!("{prism_name}.prism.bin"));
            let mut dictionaries = vec![dictionary];
            dictionaries.extend(schema.get_list(c"translator/packs")?);
            drop(schema);
            let mut stale = !prism.is_file()
                || (changes.dictionary_sources()
                    && dictionary_changed(self, shared, user, &dictionaries, changes)?);
            if before.as_deref() != Some(&after[..]) {
                if !stale
                    && before.is_some_and(|before| prism_input(&before) == prism_input(&after))
                {
                    set_prism_schema_checksum(&prism, checksum(&after))?;
                    deployed.kept.push(prism_name);
                } else {
                    stale = true;
                }
            }
            if stale {
                let source = CString::new(source.to_string_lossy().into_owned())?;
                if !self.deploy_schema(&source) {
                    return Err(io::Error::other(format!("librime could not compile {id}")));
                }
                deployed.compiled.push(id);
            }
        }
        Ok(deployed)
    }
}

/// Whether a source librime checksums for these dictionaries changed: each dictionary file, the
/// tables it imports, and its preset vocabulary.
fn dictionary_changed(
    engine: &Engine,
    shared: &Path,
    user: &Path,
    dictionaries: &[String],
    changes: &Changes,
) -> io::Result<bool> {
    if changes.listing {
        return Ok(true);
    }
    for dictionary in dictionaries {
        let file_name = format!("{dictionary}.dict.yaml");
        let mut sources = vec![file_name.clone()];
        if let Some(path) = [user, shared]
            .iter()
            .map(|root| root.join(&file_name))
            .find(|path| path.is_file())
        {
            let Some(header) = dictionary_header(&path)? else {
                return Ok(true);
            };
            let mut settings = engine.parse_config(&path, header)?;
            for table in settings.get_list(c"import_tables")? {
                sources.push(format!("{table}.dict.yaml"));
            }
            let vocabulary = settings.get_string(c"vocabulary");
            if vocabulary.is_some() || settings.get_bool(c"use_preset_vocabulary") == Some(true) {
                sources.push(format!("{}.txt", vocabulary.as_deref().unwrap_or("essay")));
            }
        }
        if sources
            .iter()
            .any(|source| changes.names.contains(&source.to_lowercase()))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The YAML document before the `...` line that starts a dictionary's entries.
fn dictionary_header(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut header = Vec::new();
    let mut reader = BufReader::new(File::open(path)?);
    loop {
        let start = header.len();
        if reader.read_until(b'\n', &mut header)? == 0 {
            return Ok(None);
        }
        if header[start..].trim_ascii_end() == b"..." {
            header.truncate(start);
            return Ok(Some(header));
        }
    }
}

/// The compiled schema's top-level `speller` and `translator` blocks, which the prism is built from.
fn prism_input(schema: &[u8]) -> Vec<&[u8]> {
    let mut blocks = Vec::new();
    let mut open = None;
    let mut offset = 0;
    for line in schema.split_inclusive(|&byte| byte == b'\n') {
        if line
            .first()
            .is_some_and(|byte| !matches!(byte, b' ' | b'\t' | b'-' | b'#' | b'\r' | b'\n'))
        {
            if let Some(start) = open.take() {
                blocks.push(&schema[start..offset]);
            }
            if line.starts_with(b"speller:") || line.starts_with(b"translator:") {
                open = Some(offset);
            }
        }
        offset += line.len();
    }
    blocks.extend(open.map(|start| &schema[start..]));
    blocks
}

/// librime's ChecksumComputer: CRC-32 from a zero register.
fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0xedb8_8320
            };
        }
    }
    !crc
}

/// Rime::Prism metadata: a 32-byte format name, then the dictionary and schema checksums.
fn set_prism_schema_checksum(prism: &Path, schema_checksum: u32) -> io::Result<()> {
    let mut file = OpenOptions::new().read(true).write(true).open(prism)?;
    let mut format = [0; 12];
    file.read_exact(&mut format)?;
    if &format != b"Rime::Prism/" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a Rime prism", prism.display()),
        ));
    }
    file.seek(SeekFrom::Start(36))?;
    file.write_all(&schema_checksum.to_le_bytes())
}

#[cfg(test)]
mod tests {
    use super::{Changes, checksum, prism_input};

    #[test]
    fn only_recorded_config_sources_reach_the_schemas() {
        let build = std::env::temp_dir().join(format!("weasel-build-{}", std::process::id()));
        std::fs::create_dir_all(&build).unwrap();
        std::fs::write(
            build.join("bo_mixin2.schema.yaml"),
            "__build_info:\n  rime_version: 1.17.0\n  timestamps:\n    bo_mixin2.custom: 0\n    default.custom: 1796986411\nengine:\n  default.custom: x\n",
        )
        .unwrap();
        std::fs::write(
            build.join("weasel.yaml"),
            "__build_info:\n  timestamps:\n    weasel.custom: 1\n",
        )
        .unwrap();
        let reach = |name: &str| {
            Changes {
                names: [name.to_owned()].into(),
                listing: false,
            }
            .reach_schemas(&build)
            .unwrap()
        };
        assert!(reach("default.custom.yaml") && reach("bo_mixin2.custom.yaml"));
        assert!(reach("bo_mixin.extended.dict.yaml") && reach("essay.txt"));
        assert!(!reach("weasel.custom.yaml") && !reach("rime.lua"));
        std::fs::remove_dir_all(build).unwrap();
    }

    #[test]
    fn matches_librime_schema_checksums() {
        assert_eq!(checksum(b"123456789"), 0xd202_d277);
    }

    #[test]
    fn a_prism_depends_only_on_speller_and_translator() {
        let schema = b"key_binder:\n  bindings:\n    - a\nspeller:\n  algebra:\n    - xform/a/b/\nswitches:\n  - name: x\ntranslator:\n  dictionary: d\n";
        let rebound = b"key_binder:\n  bindings:\n    - b\nspeller:\n  algebra:\n    - xform/a/b/\nswitches:\n  - name: y\ntranslator:\n  dictionary: d\n";
        let respelled = b"key_binder:\n  bindings:\n    - a\nspeller:\n  algebra:\n    - xform/a/c/\nswitches:\n  - name: x\ntranslator:\n  dictionary: d\n";
        assert_eq!(prism_input(schema), prism_input(rebound));
        assert_ne!(prism_input(schema), prism_input(respelled));
        assert_eq!(prism_input(schema).len(), 2);
    }
}
