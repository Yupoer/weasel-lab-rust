use std::ffi::{CStr, CString, c_void};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::time::{Duration, UNIX_EPOCH};

use crate::{Config, DataMode, Engine, ffi, read_text};

pub const INLINE_PREEDIT_CHOICE: &CStr = c"rust_options/inline_preedit";

#[derive(Clone, Copy)]
pub enum SettingsDeployment {
    CompileSchemes,
    SchemaList,
    Appearance,
}

pub struct Choice {
    pub id: String,
    pub name: String,
}

pub struct Schema {
    pub choice: Choice,
    pub details: String,
    pub enabled: bool,
    /// Keys that switch the rest of the input to another dictionary, as the schema's
    /// translators declare them.
    pub prefixes: Vec<Prefix>,
    /// The states of each switch the schema menu offers, such as 中文 and 英文.
    pub switches: Vec<Vec<String>>,
}

pub struct Prefix {
    pub keys: String,
    /// The key that ends the prefixed input and returns to the schema.
    pub suffix: Option<String>,
    /// What the composition shows after the prefix, such as 《注音文》.
    pub name: Option<String>,
}

/// What a fresh installation uses: the shared data before any user customization.
pub struct Defaults {
    pub schemas: Vec<bool>,
    pub color_scheme: Option<usize>,
    pub inline_preedit: bool,
}

pub struct Settings {
    engine: Engine,
    levers: ffi::LeversApi,
    shared: PathBuf,
    user: PathBuf,
    pub schemas: Vec<Schema>,
    pub hotkeys: String,
    pub schemes: Vec<Choice>,
    pub color_scheme: Option<String>,
    pub inline_preedit: bool,
    inline_choice: Option<bool>,
}

impl Engine {
    pub fn read_schema_ids(&self, path: &Path, list: &CStr) -> io::Result<Vec<String>> {
        let mut config = read_config(self, path, fs::read(path)?)?;
        schema_ids(&mut config, list)
    }

    /// Parses YAML text, such as a compiled schema or a dictionary header, without deploying it.
    pub fn parse_config(&self, path: &Path, yaml: Vec<u8>) -> io::Result<Config<'_>> {
        read_config(self, path, yaml)
    }
}

impl Config<'_> {
    /// The string items of a list, or none if the list is absent.
    pub fn get_list(&mut self, key: &CStr) -> io::Result<Vec<String>> {
        let prefix = key.to_str().map_err(io::Error::other)?;
        let items = entries(self, key, true)?.unwrap_or_default();
        items
            .into_iter()
            .map(|item| Ok(self.get_string(&CString::new(format!("{prefix}/{item}"))?)))
            .filter_map(Result::transpose)
            .collect()
    }
}

impl Settings {
    /// Opens deployed settings without creating an input session or deploying.
    ///
    /// # Safety
    /// The DLL and process must satisfy the requirements of [`Engine::open`].
    pub unsafe fn open(dll: &Path, shared: &Path, user: &Path) -> io::Result<Self> {
        let engine = unsafe { Engine::open(dll, shared, user, DataMode::AlreadyDeployed) }?;
        let levers = engine.levers()?;
        let switcher = LeverSettings::new(&levers, unsafe { (levers.switcher_settings_init)() })?;
        // 1.17 populates both schema lists even if default.custom.yaml is absent.
        unsafe { (levers.load_settings)(switcher.ptr.as_ptr()) };
        let mut available = switcher.schema_list(true)?;
        let selected = switcher.schema_list(false)?;
        let mut schemas = Vec::new();
        for entry in selected {
            let mut schema = available
                .iter()
                .position(|schema| schema.choice.id == entry.choice.id)
                .map_or(entry, |index| available.remove(index));
            schema.enabled = true;
            schemas.push(schema);
        }
        schemas.extend(available);
        let build = user.join("build");
        for schema in &mut schemas {
            // Schemas that were never enabled are not compiled, and librime logs a warning
            // for each one it is asked to open.
            if !build.join(format!("{}.schema.yaml", schema.choice.id)).exists() {
                continue;
            }
            if let Some(mut config) = engine.schema_config(&CString::new(schema.choice.id.as_str())?) {
                (schema.prefixes, schema.switches) = schema_usage(&mut config)?;
            }
        }
        let hotkeys = unsafe { (levers.get_hotkeys)(switcher.ptr.as_ptr()) };
        let hotkeys = if hotkeys.is_null() {
            String::new()
        } else {
            unsafe { read_text(hotkeys) }?.to_owned()
        };

        let mut schemes = Vec::new();
        let mut color_scheme = None;
        let mut inline_choice = None;
        let mut inline_preedit = false;
        if let Some(mut frontend) = engine.open_config(c"weasel") {
            color_scheme = frontend.get_string(c"style/color_scheme");
            inline_choice = frontend.get_bool(INLINE_PREEDIT_CHOICE);
            inline_preedit = inline_choice
                .or_else(|| frontend.get_bool(c"style/inline_preedit"))
                .unwrap_or_default();
            for id in entries(&mut frontend, c"preset_color_schemes", false)?.unwrap_or_default() {
                let key = CString::new(format!("preset_color_schemes/{id}/name"))?;
                let name = frontend.get_string(&key).unwrap_or_else(|| id.clone());
                schemes.push(Choice { id, name });
            }
        }
        drop(switcher);
        Ok(Self {
            engine,
            levers,
            shared: shared.to_owned(),
            user: user.to_owned(),
            schemas,
            hotkeys,
            schemes,
            color_scheme,
            inline_preedit,
            inline_choice,
        })
    }

    pub fn defaults(&self) -> io::Result<Defaults> {
        let listed = self
            .engine
            .read_schema_ids(&self.shared.join("default.yaml"), c"schema_list")?;
        let path = self.shared.join("weasel.yaml");
        let mut style = read_config(&self.engine, &path, fs::read(&path)?)?;
        let color = style.get_string(c"style/color_scheme");
        Ok(Defaults {
            schemas: self
                .schemas
                .iter()
                .map(|schema| listed.contains(&schema.choice.id))
                .collect(),
            color_scheme: self
                .schemes
                .iter()
                .position(|scheme| Some(&scheme.id) == color.as_ref()),
            inline_preedit: style.get_bool(c"style/inline_preedit").unwrap_or_default(),
        })
    }

    pub fn frontend_config(&self) -> Option<Config<'_>> {
        self.engine.open_config(c"weasel")
    }

    /// Saves only changed controls and redeploys after their custom patches are written.
    pub fn apply(
        &self,
        checked: &[bool],
        scheme_index: Option<usize>,
        inline_preedit: Option<bool>,
        redeploy: impl FnOnce(SettingsDeployment) -> io::Result<()>,
    ) -> io::Result<()> {
        if checked.len() != self.schemas.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid schema selection",
            ));
        }
        let mut schema_changed = false;
        let mut newly_enabled = false;
        for (schema, &on) in self.schemas.iter().zip(checked) {
            schema_changed |= schema.enabled != on;
            newly_enabled |= on && !schema.enabled;
        }
        let new_color = scheme_index
            .map(|index| {
                self.schemes
                    .get(index)
                    .map(|choice| choice.id.as_str())
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "invalid color scheme")
                    })
            })
            .transpose()?
            .filter(|id| Some(*id) != self.color_scheme.as_deref());
        let new_inline = inline_preedit.filter(|value| Some(*value) != self.inline_choice);
        if !schema_changed && new_color.is_none() && new_inline.is_none() {
            return Ok(());
        }

        let levers = &self.levers;
        // Prepare both patches before saving either, also detecting malformed existing files.
        let default_path = self.user.join("default.custom.yaml");
        let mut selected = Vec::new();
        let schema_edit = if schema_changed {
            selected.extend(
                self.schemas
                    .iter()
                    .zip(checked)
                    .filter_map(|(schema, &on)| on.then_some(schema.choice.id.as_str())),
            );
            if selected.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "enable at least one schema",
                ));
            }
            let custom = LeverSettings::new(levers, unsafe { (levers.switcher_settings_init)() })?;
            let before = custom.load(&self.engine, &default_path)?;
            let ids = selected
                .iter()
                .map(|&id| CString::new(id))
                .collect::<Result<Vec<_>, _>>()?;
            let args: Vec<_> = ids.iter().map(|id| id.as_ptr()).collect();
            let count = i32::try_from(args.len()).map_err(io::Error::other)?;
            if unsafe { (levers.select_schemas)(custom.ptr.as_ptr(), args.as_ptr(), count) } == 0 {
                return Err(io::Error::other("librime could not set the schema list"));
            }
            Some((custom, before))
        } else {
            None
        };

        let style_path = self.user.join("weasel.custom.yaml");
        let style_edit = if new_color.is_some() || new_inline.is_some() {
            let custom = LeverSettings::new(levers, unsafe {
                (levers.custom_settings_init)(c"weasel".as_ptr(), c"WeaselRust::Settings".as_ptr())
            })?;
            let before = custom.load(&self.engine, &style_path)?;
            if let Some(color) = new_color {
                let value = CString::new(color)?;
                if unsafe {
                    (levers.customize_string)(
                        custom.ptr.as_ptr(),
                        c"style/color_scheme".as_ptr(),
                        value.as_ptr(),
                    )
                } == 0
                {
                    return Err(io::Error::other("librime could not set the color scheme"));
                }
            }
            if let Some(inline) = new_inline
                && unsafe {
                    (levers.customize_bool)(
                        custom.ptr.as_ptr(),
                        INLINE_PREEDIT_CHOICE.as_ptr(),
                        i32::from(inline),
                    )
                } == 0
            {
                return Err(io::Error::other("librime could not set inline preedit"));
            }
            Some((custom, before))
        } else {
            None
        };

        if let Some((custom, before)) = schema_edit {
            custom.save(&default_path, before)?;
            let mut saved = read_config(&self.engine, &default_path, fs::read(&default_path)?)?;
            if schema_ids(&mut saved, c"patch/schema_list")? != selected {
                return Err(io::Error::other("the schema list was not saved"));
            }
        }
        if let Some((custom, before)) = style_edit {
            custom.save(&style_path, before)?;
            let mut saved = read_config(&self.engine, &style_path, fs::read(&style_path)?)?;
            let keys = entries(&mut saved, c"patch", false)?.unwrap_or_default();
            if new_color.is_some() && !keys.iter().any(|key| key == "style/color_scheme") {
                return Err(io::Error::other("the color scheme was not saved"));
            }
            if new_inline.is_some()
                && !keys
                    .iter()
                    .any(|key| key.as_bytes() == INLINE_PREEDIT_CHOICE.to_bytes())
            {
                return Err(io::Error::other("the inline preedit setting was not saved"));
            }
        }

        let deployment = if newly_enabled {
            SettingsDeployment::CompileSchemes
        } else if schema_changed {
            SettingsDeployment::SchemaList
        } else {
            SettingsDeployment::Appearance
        };
        redeploy(deployment).map_err(|error| {
            io::Error::other(format!(
                "settings were saved but deployment failed: {error}"
            ))
        })?;
        if schema_changed {
            if self
                .engine
                .read_schema_ids(&self.user.join("build/default.yaml"), c"schema_list")?
                != selected
            {
                return Err(io::Error::other(
                    "the deployed schema list does not match the selection",
                ));
            }
        }
        if new_color.is_some() || new_inline.is_some() {
            let mut deployed = self
                .engine
                .open_config(c"weasel")
                .ok_or_else(|| io::Error::other("could not read deployed weasel.yaml"))?;
            if new_color.is_some_and(|color| {
                deployed.get_string(c"style/color_scheme").as_deref() != Some(color)
            }) {
                return Err(io::Error::other(
                    "the deployed color scheme does not match the selection",
                ));
            }
            if new_inline
                .is_some_and(|value| deployed.get_bool(INLINE_PREEDIT_CHOICE) != Some(value))
            {
                return Err(io::Error::other(
                    "the deployed inline preedit setting does not match the selection",
                ));
            }
        }
        Ok(())
    }
}

struct LeverSettings<'a> {
    api: &'a ffi::LeversApi,
    ptr: NonNull<c_void>,
}

impl<'a> LeverSettings<'a> {
    fn new(api: &'a ffi::LeversApi, ptr: *mut c_void) -> io::Result<Self> {
        let ptr =
            NonNull::new(ptr).ok_or_else(|| io::Error::other("librime could not open settings"))?;
        Ok(Self { api, ptr })
    }

    fn schema_list(&self, available: bool) -> io::Result<Vec<Schema>> {
        let get_list = if available {
            self.api.get_available_schema_list
        } else {
            self.api.get_selected_schema_list
        };
        let mut raw = ffi::SchemaList::default();
        if unsafe { get_list(self.ptr.as_ptr(), &mut raw) } == 0 {
            return Ok(Vec::new());
        }
        // The levers API owns the array and its strings up to schema_list_destroy.
        let result = unsafe { std::slice::from_raw_parts(raw.list, raw.size) }
            .iter()
            .map(|item| {
                let id = unsafe { read_text(item.schema_id) }?.to_owned();
                let name = if available {
                    unsafe { read_text(item.name) }?.to_owned()
                } else {
                    id.clone()
                };
                let mut details = name.clone();
                if available {
                    for get in [self.api.get_schema_author, self.api.get_schema_description] {
                        let text = unsafe { get(item.reserved) };
                        if !text.is_null() {
                            details.push_str("\n\n");
                            details.push_str(unsafe { read_text(text) }?);
                        }
                    }
                }
                Ok(Schema {
                    choice: Choice { id, name },
                    details,
                    enabled: false,
                    prefixes: Vec::new(),
                    switches: Vec::new(),
                })
            })
            .collect();
        unsafe { (self.api.schema_list_destroy)(&mut raw) };
        result
    }

    fn load(&self, engine: &Engine, path: &Path) -> io::Result<Option<u64>> {
        let modified = match fs::read(path) {
            Ok(bytes) => {
                if !String::from_utf8_lossy(&bytes)
                    .trim_start_matches('\u{feff}')
                    .lines()
                    .all(|line| {
                        let line = line.trim();
                        line.is_empty() || line.starts_with('#')
                    })
                {
                    let mut config = read_config(engine, path, bytes)?;
                    let root = entries(&mut config, c"", false)?;
                    if root.is_none_or(|keys| keys.iter().any(|key| key == "patch"))
                        && entries(&mut config, c"patch", false)?.is_none()
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("{} must contain a patch mapping", path.display()),
                        ));
                    }
                }
                Some(modified_second(path)?)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        if unsafe { (self.api.load_settings)(self.ptr.as_ptr()) } == 0 && modified.is_some() {
            return Err(io::Error::other(format!(
                "librime could not load {}",
                path.display()
            )));
        }
        Ok(modified)
    }

    fn save(&self, path: &Path, before: Option<u64>) -> io::Result<()> {
        // 1.17 reports that it attempted to save; the caller reads the file back.
        if unsafe { (self.api.save_settings)(self.ptr.as_ptr()) } == 0 {
            return Err(io::Error::other(format!(
                "librime could not save {}",
                path.display()
            )));
        }
        // Rime 1.17 compares whole seconds and otherwise skips a same-second edit.
        if let Some(second) = before
            && modified_second(path)? == second
        {
            // Use the middle of the next second; Rime converts between two clocks.
            let next = UNIX_EPOCH + Duration::new(second + 1, 500_000_000);
            fs::OpenOptions::new()
                .write(true)
                .open(path)?
                .set_modified(next)?;
        }
        Ok(())
    }
}

impl Drop for LeverSettings<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.custom_settings_destroy)(self.ptr.as_ptr()) };
    }
}

fn modified_second(path: &Path) -> io::Result<u64> {
    let timestamp = fs::metadata(path)?.modified()?;
    Ok(timestamp
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs())
}

fn read_config<'a>(engine: &'a Engine, path: &Path, bytes: Vec<u8>) -> io::Result<Config<'a>> {
    let yaml = CString::new(bytes)?;
    let mut raw = ffi::Config::default();
    if unsafe { (engine.api.config_init)(&mut raw) } == 0 {
        return Err(io::Error::other("librime could not allocate configuration"));
    }
    let mut config = Config { engine, raw };
    if unsafe { (engine.api.config_load_string)(&mut config.raw, yaml.as_ptr()) } == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("could not parse {}", path.display()),
        ));
    }
    Ok(config)
}

fn entries(config: &mut Config<'_>, key: &CStr, list: bool) -> io::Result<Option<Vec<String>>> {
    let api = &config.engine.api;
    let mut raw = ffi::ConfigIterator::default();
    let begin = if list {
        api.config_begin_list
    } else {
        api.config_begin_map
    };
    if unsafe { begin(&mut raw, &mut config.raw, key.as_ptr()) } == 0 {
        return Ok(None);
    }
    let result: io::Result<Vec<_>> = std::iter::from_fn(|| {
        (unsafe { (api.config_next)(&mut raw) } != 0)
            .then(|| unsafe { read_text(raw.key) }.map(str::to_owned))
    })
    .collect();
    unsafe { (api.config_end)(&mut raw) };
    result.map(Some)
}

fn schema_usage(config: &mut Config<'_>) -> io::Result<(Vec<Prefix>, Vec<Vec<String>>)> {
    let mut prefixes = Vec::new();
    for component in config.get_list(c"engine/translators")? {
        // A Lua component names its settings after its last @, like the built-in ones.
        let Some((_, name)) = component.rsplit_once('@') else {
            continue;
        };
        let mut get = |key: &str| -> io::Result<Option<String>> {
            Ok(config
                .get_string(&CString::new(format!("{name}/{key}"))?)
                .filter(|value| !value.trim().is_empty()))
        };
        if let Some(keys) = get("prefix")? {
            prefixes.push(Prefix {
                keys,
                suffix: get("suffix")?,
                name: get("tips")?.map(|tips| tips.trim_end_matches(['▶', ' ']).to_owned()),
            });
        }
    }
    let mut switches = Vec::new();
    for item in entries(config, c"switches", true)?.unwrap_or_default() {
        let states = config.get_list(&CString::new(format!("switches/{item}/states"))?)?;
        if !states.is_empty() {
            switches.push(states);
        }
    }
    Ok((prefixes, switches))
}

fn schema_ids(config: &mut Config<'_>, key: &CStr) -> io::Result<Vec<String>> {
    let prefix = key.to_str().map_err(io::Error::other)?;
    entries(config, key, true)?
        .unwrap_or_default()
        .into_iter()
        .map(|item| {
            let path = CString::new(format!("{prefix}/{item}/schema"))?;
            config.get_string(&path).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "schema list has an incomplete entry",
                )
            })
        })
        .collect()
}
