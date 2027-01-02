use std::collections::{HashMap, hash_map::Entry};
use std::ffi::{CStr, CString};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::sync::mpsc::{self, Sender, SyncSender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use weasel_native_protocol::{
    Candidate, Composition, ControlAction, ControlResult, DictionaryAction, Frame, MAX_MESSAGE,
    Menu, PanelColors, Reply, Request, decode_request, encode, instance_mutex_name, pipe_name,
};
use weasel_rime_engine::deploy::Changes;
use weasel_rime_engine::settings::INLINE_PREEDIT_CHOICE;
use weasel_rime_engine::{Config as RimeConfig, DataMode, Engine, KeyEvent, Session};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, NTSTATUS, SYSTEMTIME,
};
use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, CreateMutexW, GetCurrentProcess, GetCurrentThread,
    MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_NORMAL, OpenMutexW, ProcessMemoryPriority,
    SetPriorityClass, SetProcessInformation, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};

use crate::data::{Config, installed_root};
use crate::deploy::{
    changed_sources, last_build_time, save_source_manifest, stabilize_shared_config_times,
};
use crate::dictionary;
use crate::frontend::{self, INLINE, LABEL_FORMAT};
use crate::pipe::Pipe;
use crate::staged_settings;

type Peer = usize;

fn local_timestamp() -> String {
    let mut now = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    unsafe { GetLocalTime(&mut now) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond, now.wMilliseconds
    )
}

/// Writes a timestamped line for the Log folder. Input keeps working when nobody reads the stream:
/// a failed `println!` panics, and the release build aborts on a panic.
macro_rules! log {
    ($stream:ident, $($arg:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(io::$stream(), "[{}] {}", crate::server::local_timestamp(), format_args!($($arg)*));
    }};
}

struct Connected<'a> {
    application: CString,
    session: Option<FrontendSession<'a>>,
    saved_mode: Option<bool>,
}

fn close_engine_sessions<'a>(
    peers: &mut HashMap<Peer, Connected<'a>>,
    resident: &mut Option<Session<'a>>,
) {
    *resident = None;
    reset_peer_sessions(peers);
}

fn reset_peer_sessions(peers: &mut HashMap<Peer, Connected<'_>>) {
    for peer in peers.values_mut() {
        peer.session = None;
        peer.saved_mode = None;
    }
}

/// librime unloads a dictionary when its last session closes. A session opened after that took
/// up to 280 ms to open and 390 ms for its first key, past the TIP's 120 ms budget, so those keys
/// reached the application as English. This session holds the dictionaries and user databases.
fn resident_session(engine: &Engine) -> Option<Session<'_>> {
    let mut session = match engine.create_session() {
        Ok(session) => session,
        Err(error) => {
            log!(
                stderr,
                "Failed to create resident Rime session (dictionaries may unload): {error}"
            );
            return None;
        }
    };
    session.set_option(c"ascii_mode", false);
    // Translators open their dictionaries on the first lookup.
    session.process_key(KeyEvent {
        keysym: 0x61,
        modifiers: 0,
    });
    session.clear();
    Some(session)
}

/// Task Scheduler starts the server at priority 7: below-normal CPU, low I/O and low memory
/// priority. Under memory pressure Windows then evicts the mapped dictionaries first and reads
/// them back behind other I/O, so keys stall for seconds. Run like the input it answers,
/// whatever started the server.
fn raise_priority() {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSetInformationProcess(
            process: HANDLE,
            class: i32,
            information: *const std::ffi::c_void,
            length: u32,
        ) -> NTSTATUS;
    }
    const PROCESS_IO_PRIORITY: i32 = 33;
    let io_priority_normal = 2u32;
    let process = unsafe { GetCurrentProcess() };
    if unsafe { SetPriorityClass(process, ABOVE_NORMAL_PRIORITY_CLASS) } == 0
        || unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) } == 0
    {
        log!(
            stderr,
            "Weasel Rust server CPU priority: {}",
            io::Error::last_os_error()
        );
    }
    let memory = MEMORY_PRIORITY_INFORMATION {
        MemoryPriority: MEMORY_PRIORITY_NORMAL,
    };
    if unsafe {
        SetProcessInformation(
            process,
            ProcessMemoryPriority,
            (&raw const memory).cast(),
            size_of_val(&memory) as u32,
        )
    } == 0
    {
        log!(
            stderr,
            "Weasel Rust server memory priority: {}",
            io::Error::last_os_error()
        );
    }
    let status = unsafe {
        NtSetInformationProcess(
            process,
            PROCESS_IO_PRIORITY,
            (&raw const io_priority_normal).cast(),
            size_of_val(&io_priority_normal) as u32,
        )
    };
    if status < 0 {
        log!(stderr, "Weasel Rust server I/O priority: NTSTATUS {status:#x}");
    }
}

struct FrontendSession<'a> {
    engine: Session<'a>,
    schema: Option<CString>,
    inline_override: Option<bool>,
    base_inline: bool,
    inline: bool,
    base_label_format: String,
    label_format: String,
    composing: bool,
}

impl<'a> FrontendSession<'a> {
    fn open(
        engine: &'a Engine,
        application: &CStr,
        frontend: Option<&mut RimeConfig<'_>>,
    ) -> io::Result<Self> {
        let mut session = engine.create_session()?;
        session.set_property(c"client_app", application);
        session.set_property(c"client_type", c"tsf");
        let (mut inline_override, mut base_inline, mut base_label_format) = (None, false, None);
        if let Some(frontend) = frontend {
            let app = application
                .to_str()
                .expect("validated UTF-8 application name");
            if let Some(ascii_mode) = frontend.get_bool(&frontend::app_key(app, "ascii_mode")) {
                session.set_option(c"ascii_mode", ascii_mode);
            }
            inline_override = frontend
                .get_bool(INLINE_PREEDIT_CHOICE)
                .or_else(|| frontend.get_bool(&frontend::app_key(app, "inline_preedit")));
            base_inline = frontend.get_bool(INLINE).unwrap_or(false);
            base_label_format = frontend.get_string(LABEL_FORMAT);
        }
        Ok(Self {
            engine: session,
            schema: None,
            inline_override,
            base_inline,
            inline: false,
            base_label_format: base_label_format.unwrap_or_else(|| "%s.".into()),
            label_format: String::new(),
            composing: false,
        })
    }

    fn refresh_schema(&mut self) {
        let mut buffer = [0; 128];
        let schema = self.engine.schema_id(&mut buffer).unwrap_or(c"");
        if self.schema.as_deref() == Some(schema) {
            return;
        }
        let mut config = self.engine.schema_config(schema);
        self.inline = self
            .inline_override
            .or_else(|| config.as_mut().and_then(|config| config.get_bool(INLINE)))
            .unwrap_or(self.base_inline);
        self.label_format = config
            .as_mut()
            .and_then(|config| config.get_string(LABEL_FORMAT))
            .unwrap_or_else(|| self.base_label_format.clone());
        drop(config);
        self.engine.set_option(c"inline_preedit", self.inline);
        self.engine.set_option(c"soft_cursor", !self.inline);
        self.schema = Some(CStr::to_owned(schema));
    }
}

enum Event {
    Request(Peer, Request, SyncSender<Reply>),
    Disconnected(Peer),
    ListenFailed(io::Error),
    Shutdown,
}

enum SettingsReload {
    Appearance,
    SchemaList,
    PreparedBuild(u64),
}

/// True when a server instance for `pipe_name` is already starting or running in this session.
pub(crate) fn instance_exists(pipe_name: &[u16]) -> bool {
    let mutex_name = instance_mutex_name(pipe_name, "Instance");
    let handle = unsafe { OpenMutexW(SYNCHRONIZE, 0, mutex_name.as_ptr()) };
    if handle.is_null() {
        return false;
    }
    drop(unsafe { OwnedHandle::from_raw_handle(handle) });
    true
}

/// Reserves a session-local single-instance lock before loading Rime, so a duplicate server
/// fails immediately without exposing the named pipe while dictionaries are still warming up.
fn reserve_instance(pipe_name: &[u16]) -> io::Result<OwnedHandle> {
    let mutex_name = instance_mutex_name(pipe_name, "Instance");
    let handle = unsafe { CreateMutexW(ptr::null(), 0, mutex_name.as_ptr()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let guard = unsafe { OwnedHandle::from_raw_handle(handle) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "another Weasel Rust server is already running",
        ));
    }
    Ok(guard)
}

pub(crate) fn run(config: Config) -> io::Result<()> {
    let name = pipe_name()?;
    let _instance = reserve_instance(&name)?;
    raise_priority();
    if weasel_native_protocol::update::installed_release().is_some() {
        crate::schedule::start()?;
    }
    let zhuyin_updated = match crate::zhuyin_direct::ensure_installed(&config.shared, &config.user) {
        Ok(updated) => updated,
        Err(error) => {
            log!(stderr, "Could not install direct Bopomofo filter: {error}");
            false
        }
    };
    if matches!(config.mode, DataMode::Deploy) {
        stabilize_shared_config_times(&config.shared)?;
    }
    // The operator supplies a trusted librime DLL. Only this thread owns and calls the engine.
    let engine = unsafe { Engine::open(&config.dll, &config.shared, &config.user, config.mode)? };
    if matches!(config.mode, DataMode::Deploy)
        && config.shared.join("weasel.yaml").is_file()
        && !engine.deploy_config_file(c"weasel.yaml", c"config_version")
    {
        return Err(io::Error::other("librime could not deploy weasel.yaml"));
    }
    let read_frontend = || {
        if config.user.join("build/weasel.yaml").is_file()
            || config.shared.join("build/weasel.yaml").is_file()
        {
            engine.open_config(c"weasel")
        } else {
            None
        }
    };
    let mut frontend = read_frontend();
    let mut colors = frontend
        .as_mut()
        .map_or_else(PanelColors::default, frontend::palette);

    let has_schema = schema_loaded(&engine);
    let startup_redeploy = startup_redeploy_plan(has_schema, zhuyin_updated, config.mode);
    let mut sessions = HashMap::new();
    let mut pending_settings = None;
    let mut deployed_at = last_build_time(&config);
    let mut resident = None;
    // `_` keeps the engine's lifetime; a `'_` here would ask for any lifetime instead.
    let redeploy = |sessions: &mut HashMap<Peer, _>,
                    resident: &mut Option<_>,
                    frontend: &mut Option<_>,
                    colors: &mut PanelColors,
                    deployed_at: &mut Option<SystemTime>,
                    rebuild: Rebuild| {
        let changes = match (rebuild, *deployed_at) {
            (Rebuild::IfChanged, Some(at)) if schema_loaded(&engine) => {
                Some(changed_sources(&config, at))
            }
            _ => None,
        };
        if changes.as_ref().is_some_and(Changes::is_empty) {
            let count = sessions.len();
            reset_peer_sessions(sessions);
            log!(
                stdout,
                "Redeployed (no source changes; reset {count} peer sessions)"
            );
            return Ok(());
        }
        // The resident session holds the compiled schemas and the files a deploy rewrites.
        let appearance_only = changes.as_ref().is_some_and(|changes| {
            !changes
                .reach_schemas(&config.user.join("build"))
                .unwrap_or(true)
        });
        if appearance_only {
            reset_peer_sessions(sessions);
        } else {
            close_engine_sessions(sessions, resident);
        }
        drop(frontend.take());
        let mut started = None;
        let result = (|| {
            stabilize_shared_config_times(&config.shared)?;
            // After the file times stabilizing rewrites, before anything librime reads.
            started = Some(SystemTime::now());
            let timer = Instant::now();
            match &changes {
                _ if appearance_only => {}
                Some(changes) => {
                    let deployed = engine.deploy_changes(&config.shared, &config.user, changes)?;
                    log!(
                        stdout,
                        "Redeployed changes in {:?}: compiled {:?}, kept prisms {:?}",
                        timer.elapsed(),
                        deployed.compiled,
                        deployed.kept
                    );
                }
                None => {
                    engine.redeploy()?;
                    log!(stdout, "Redeployed everything in {:?}", timer.elapsed());
                }
            }
            deploy_appearance(&engine, &config)
        })();
        if result.is_ok() {
            *deployed_at = started;
            if let Some(at) = started
                && let Err(error) = save_source_manifest(&config, at)
            {
                log!(stderr, "Could not save deploy source manifest: {error}");
            }
        }
        // Reload the dictionaries before replying, so no application's first key waits for it.
        if resident.is_none() {
            *resident = resident_session(&engine);
        }
        *frontend = read_frontend();
        *colors = frontend
            .as_mut()
            .map_or_else(PanelColors::default, frontend::palette);
        result
    };
    let mut health = Health::default();
    // Complete any mandatory initial deploy and warm dictionaries before creating the pipe so
    // clients never connect and time out in Request::Open (os error 258) while startup blocks.
    if startup_redeploy == StartupRedeploy::BeforePipe {
        crate::tray::deploy_status(weasel_native_protocol::menu::DEPLOY_RUNNING);
        let result = redeploy(
            &mut sessions,
            &mut resident,
            &mut frontend,
            &mut colors,
            &mut deployed_at,
            Rebuild::Always,
        );
        health.record("輸入法啟動時沒有載入輸入方案", result);
    } else if has_schema {
        resident = resident_session(&engine);
    }

    let first = Pipe::first(&name).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("could not reserve the Weasel Rust pipe: {error}"),
        )
    })?;
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("rime-listener".into())
        .spawn(move || {
            if let Err(error) = listen(first, &name, &tx) {
                let _ = tx.send(Event::ListenFailed(error));
            }
        })?;
    println!("Weasel Rust server ready (librime {})", engine.version()?);
    let installed = installed_root()?;
    let _tray = if config.user.parent().is_some_and(|root| {
        root.as_os_str()
            .eq_ignore_ascii_case(installed.as_os_str())
    }) {
        match crate::tray::start() {
            Ok(tray) => Some(tray),
            Err(error) => {
                log!(stderr, "Weasel Rust tray: {error}");
                None
            }
        }
    } else {
        None
    };
    if startup_redeploy == StartupRedeploy::BackgroundStaged {
        spawn_staged_redeploy(config.clone(), "啟用預覽注音文候選", Rebuild::IfChanged);
    }
    for event in rx {
        match event {
            Event::Request(
                _,
                Request::Control {
                    user_directory,
                    action,
                },
                reply,
            ) => {
                let reload = match &action {
                    ControlAction::DeployAppearance => Some(SettingsReload::Appearance),
                    ControlAction::DeploySchemaList => Some(SettingsReload::SchemaList),
                    ControlAction::PublishSchemaBuild { stage_id } => {
                        Some(SettingsReload::PreparedBuild(*stage_id))
                    }
                    _ => None,
                };
                let result = if config.user.to_str() != Some(user_directory.as_str()) {
                    Some(Err(io::Error::other(
                        "the running Rust server uses a different data directory",
                    )))
                } else if let Some(reload) = reload {
                    if pending_settings.is_some() {
                        Some(Err(io::Error::other(
                            "another settings save is waiting for input to finish",
                        )))
                    } else {
                        pending_settings = Some((reload, reply.clone()));
                        None
                    }
                } else {
                    Some(match action {
                        ControlAction::Ready => Ok(ControlResult::Ready {
                            pid: std::process::id(),
                        }),
                        ControlAction::Stop => Ok(ControlResult::Stopping {
                            pid: std::process::id(),
                        }),
                        ControlAction::Redeploy => redeploy(
                            &mut sessions,
                            &mut resident,
                            &mut frontend,
                            &mut colors,
                            &mut deployed_at,
                            Rebuild::IfChanged,
                        )
                        .map(|()| ControlResult::Done),
                        ControlAction::Sync => {
                            close_engine_sessions(&mut sessions, &mut resident);
                            dictionary::verify_sync_location(&engine, &config)
                                .and_then(|()| engine.sync_user_data())
                                .map(|()| ControlResult::Done)
                        }
                        ControlAction::Dictionary(action) => {
                            if !matches!(action, DictionaryAction::List) {
                                close_engine_sessions(&mut sessions, &mut resident);
                            }
                            dictionary::execute(&engine, &config, action)
                        }
                        ControlAction::DeployAppearance
                        | ControlAction::DeploySchemaList
                        | ControlAction::PublishSchemaBuild { .. } => unreachable!(),
                    })
                };
                if let Some(result) = result {
                    let _ = reply.send(
                        result.map_or_else(|error| Reply::Error(error.to_string()), Reply::Control),
                    );
                }
            }
            Event::Request(peer, request, reply) => {
                let request_kind = match &request {
                    Request::Open { .. } => "open",
                    Request::Key { .. } => "key",
                    Request::Select { .. } => "select",
                    Request::Page { .. } => "page",
                    Request::Clear => "clear",
                    Request::Disarm => "disarm",
                    Request::Control { .. } => "control",
                };
                let is_open = matches!(request, Request::Open { .. });
                let letter = matches!(request, Request::Key { keysym, modifiers: 0 } if (0x61..=0x7a).contains(&keysym));
                let key = match request {
                    Request::Key { keysym, modifiers } => Some((keysym, modifiers)),
                    _ => None,
                };
                let before = sessions.get(&peer).and_then(|connected| {
                    let session = connected.session.as_ref()?;
                    Some((session.engine.is_ascii(), session.schema.clone()))
                });
                let timer = Instant::now();
                let reply_value = match handle(
                    &engine,
                    frontend.as_mut(),
                    colors,
                    sessions.entry(peer),
                    request,
                ) {
                    Ok(frame) => Reply::Input(frame),
                    Err(error) => {
                        let app = sessions
                            .get(&peer)
                            .map(|c| c.application.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "<unopened>".into());
                        log!(
                            stderr,
                            "Request {request_kind} failed for peer {peer} ({app:?}): {error}"
                        );
                        Reply::Error(error.to_string())
                    }
                };
                let lost = match &reply_value {
                    Reply::Input(frame) => {
                        !frame.ascii_mode
                            && !frame.handled
                            && frame.composition.is_none()
                            && frame.commit.is_none()
                    }
                    _ => true,
                };
                let reply_is_err = matches!(reply_value, Reply::Error(_));
                let opened_ascii = if is_open {
                    match &reply_value {
                        Reply::Input(frame) => Some(frame.ascii_mode),
                        _ => None,
                    }
                } else {
                    None
                };
                let _ = reply.send(reply_value);
                // Keys past the TIP's budget reach the application as English.
                if timer.elapsed() >= SLOW_REQUEST {
                    let app = sessions
                        .get(&peer)
                        .map(|c| c.application.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "<unopened>".into());
                    log!(
                        stdout,
                        "Slow request ({request_kind}) for {app:?} after {:?}",
                        timer.elapsed()
                    );
                }
                if let (Some(ascii_mode), Some(connected)) = (opened_ascii, sessions.get(&peer)) {
                    let schema = connected
                        .session
                        .as_ref()
                        .and_then(|session| session.schema.as_ref());
                    let broken_schema =
                        schema.is_none_or(|id| id.to_bytes().is_empty() || id.to_bytes().starts_with(b"."));
                    if ascii_mode || broken_schema {
                        log!(
                            stdout,
                            "{:?} opened session in initial state ascii_mode={ascii_mode} schema={schema:?}",
                            connected.application
                        );
                    }
                }
                if letter && lost {
                    let (app, schema) = sessions.get(&peer).map_or_else(
                        || ("<unopened>".into(), None),
                        |connected| {
                            (
                                connected.application.to_string_lossy().into_owned(),
                                connected
                                    .session
                                    .as_ref()
                                    .and_then(|session| session.schema.clone()),
                            )
                        },
                    );
                    let mods = key.map_or(0, |(_, m)| m);
                    log!(
                        stderr,
                        "Unhandled letter in Chinese mode for {app:?} (schema={schema:?}, modifiers={mods:#x}, reply_err={reply_is_err})"
                    );
                }
                // A mode or schema switch the user did not mean shows up as "only English".
                if let (Some((keysym, modifiers)), Some((was_ascii, was_schema)), Some(connected)) =
                    (key, before, sessions.get(&peer))
                    && let Some(session) = &connected.session
                {
                    if session.engine.is_ascii() != was_ascii {
                        log!(
                            stdout,
                            "{:?} switched to {} on key {keysym:#x} with modifiers {modifiers:#x}",
                            connected.application,
                            if was_ascii { "Chinese" } else { "English" },
                        );
                    }
                    if session.schema != was_schema {
                        log!(
                            stdout,
                            "{:?} switched schema {:?} -> {:?} on key {keysym:#x} with modifiers {modifiers:#x}",
                            connected.application, was_schema, session.schema,
                        );
                    }
                }
                // The key has been answered; a repair only delays the keys after it.
                match health.observe(letter, lost) {
                    Some(Repair::Session) => {
                        if let Some(connected) = sessions.get_mut(&peer)
                            && let Some(session) = connected.session.take()
                        {
                            connected.saved_mode = Some(session.engine.is_ascii());
                        }
                        log!(
                            stdout,
                            "Automatic repair: reopened a session that lost Chinese input"
                        );
                    }
                    Some(Repair::Redeploy) => {
                        health.begin_redeploy();
                        spawn_staged_redeploy(
                            config.clone(),
                            "偵測到無法輸入中文",
                            Rebuild::Always,
                        );
                    }
                    None => {}
                }
            }
            Event::Disconnected(peer) => {
                sessions.remove(&peer);
            }
            Event::ListenFailed(error) => return Err(error),
            Event::Shutdown => break,
        }
        // Let the existing composition commit or cancel before replacing its workspace.
        if pending_settings.is_some()
            && sessions.values().all(|peer| {
                peer.session
                    .as_ref()
                    .is_none_or(|session| !session.composing)
            })
        {
            let (reload, reply) = pending_settings.take().expect("a settings save is pending");
            if !matches!(reload, SettingsReload::Appearance) {
                resident = None;
            }
            for peer in sessions.values_mut() {
                if let Some(session) = peer.session.take() {
                    peer.saved_mode = Some(session.engine.is_ascii());
                }
            }
            drop(frontend.take());
            let result = (|| {
                match reload {
                    SettingsReload::Appearance => deploy_appearance(&engine, &config)?,
                    SettingsReload::SchemaList => {
                        if !engine.deploy_config_file(c"default.yaml", c"config_version") {
                            return Err(io::Error::other(
                                "librime could not update the schema list",
                            ));
                        }
                        deploy_appearance(&engine, &config)?;
                    }
                    SettingsReload::PreparedBuild(id) => {
                        staged_settings::publish(&config, id)?;
                        deployed_at = last_build_time(&config);
                    }
                }
                Ok(ControlResult::Done)
            })();
            frontend = read_frontend();
            colors = frontend
                .as_mut()
                .map_or_else(PanelColors::default, frontend::palette);
            let _ = reply
                .send(result.map_or_else(|error| Reply::Error(error.to_string()), Reply::Control));
        }
        if resident.is_none() {
            resident = resident_session(&engine);
        }
    }
    Ok(())
}

const SLOW_REQUEST: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
enum Rebuild {
    Always,
    IfChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartupRedeploy {
    None,
    BeforePipe,
    BackgroundStaged,
}

fn startup_redeploy_plan(
    has_schema: bool,
    zhuyin_updated: bool,
    mode: DataMode,
) -> StartupRedeploy {
    if !has_schema {
        StartupRedeploy::BeforePipe
    } else if zhuyin_updated && matches!(mode, DataMode::AlreadyDeployed) {
        StartupRedeploy::BackgroundStaged
    } else {
        StartupRedeploy::None
    }
}

fn spawn_staged_redeploy(config: Config, reason: &'static str, rebuild: Rebuild) {
    if let Err(error) = thread::Builder::new()
        .name("staged-redeploy".into())
        .spawn(move || {
            let result = crate::control::deploying(|| {
                let changes = match rebuild {
                    Rebuild::Always => None,
                    Rebuild::IfChanged => {
                        let changes =
                            last_build_time(&config).map(|at| changed_sources(&config, at));
                        if changes.as_ref().is_some_and(Changes::is_empty) {
                            return Ok(());
                        }
                        changes
                    }
                };
                let stage = staged_settings::Stage::prepare_redeploy(&config, changes.as_ref())?;
                if let Err(error) = crate::control::redeploy(
                    &config,
                    ControlAction::PublishSchemaBuild {
                        stage_id: stage.id(),
                    },
                ) {
                    let _ = stage.abort();
                    return Err(error);
                }
                if let Err(error) = stage.finish() {
                    log!(
                        stderr,
                        "Automatic redeploy published, but the private build could not be removed: {error}"
                    );
                }
                Ok(())
            });
            match result {
                Ok(()) => log!(stdout, "Automatic redeploy: {reason}"),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::BrokenPipe
                    ) =>
                {
                    log!(
                        stdout,
                        "Automatic redeploy skipped ({reason}): server stopped ({error})"
                    );
                }
                Err(error) => {
                    log!(stderr, "Automatic redeploy failed ({reason}): {error}");
                    notify(format!("{reason}，自動重新部署失敗：{error}"), true);
                }
            }
        })
    {
        log!(
            stderr,
            "Failed to start background redeploy ({reason}): {error}"
        );
    }
}

/// Watches for the "only English comes out" failure: in Chinese mode, plain lowercase letters that
/// librime neither handles, composes, nor commits. Every input schema takes those keys.
#[derive(Default)]
struct Health {
    misses: u32,
    session_reopened: bool,
    repaired: Option<Instant>,
    gave_up: bool,
}

#[derive(Debug, PartialEq)]
enum Repair {
    /// Reopen the failing application's session over the loaded dictionaries, in about 25 ms.
    Session,
    /// A reopened session failed the same way, so the deployed data itself is broken.
    Redeploy,
}

impl Health {
    const MISSES: u32 = 3;
    const RETRY: Duration = Duration::from_secs(30 * 60);

    /// Counts one key. Names a repair once lost letters show the failure.
    fn observe(&mut self, letter: bool, lost: bool) -> Option<Repair> {
        if !letter {
            return None;
        }
        if !lost {
            self.misses = 0;
            self.session_reopened = false;
            return None;
        }
        self.misses += 1;
        if self.misses < Self::MISSES {
            return None;
        }
        self.misses = 0;
        if !self.session_reopened {
            self.session_reopened = true;
            return Some(Repair::Session);
        }
        self.session_reopened = false;
        if self.repaired.is_some_and(|at| at.elapsed() < Self::RETRY) {
            // Redeploying again would only repeat the same result; tell the user once instead.
            if !self.gave_up {
                self.gave_up = true;
                log!(
                    stderr,
                    "Automatic repair skipped: redeploy cooldown active"
                );
                notify(
                    "自動重新部署後仍無法輸入中文。請重新啟動輸入法服務，或到「輸入法設定」的「錯誤日誌」查看原因。".into(),
                    true,
                );
            }
            return None;
        }
        Some(Repair::Redeploy)
    }

    fn begin_redeploy(&mut self) {
        self.session_reopened = false;
        self.repaired = Some(Instant::now());
        self.gave_up = false;
    }

    fn record(&mut self, reason: &str, result: io::Result<()>) {
        self.begin_redeploy();
        crate::tray::deploy_status(if result.is_ok() {
            weasel_native_protocol::menu::DEPLOY_DONE
        } else {
            weasel_native_protocol::menu::DEPLOY_FAILED
        });
        match result {
            Ok(()) => {
                log!(stdout, "Automatic redeploy: {reason}");
            }
            Err(error) => {
                log!(stderr, "Automatic redeploy failed ({reason}): {error}");
                notify(format!("{reason}，自動重新部署失敗：{error}"), true);
            }
        }
    }
}

fn notify(text: String, error: bool) {
    #[cfg(test)]
    let _ = (text, error);
    // Without a resident tray icon the banner waits for Windows; keep that off the engine thread.
    #[cfg(not(test))]
    thread::spawn(move || crate::tray::notify(&text, error));
}

/// librime falls back to its built-in ".default" schema, or none, when no schema is deployed.
fn schema_loaded(engine: &Engine) -> bool {
    let Ok(session) = engine.create_session() else {
        return false;
    };
    let mut buffer = [0; 128];
    session
        .schema_id(&mut buffer)
        .is_some_and(|id| !id.is_empty() && !id.to_bytes().starts_with(b"."))
}

fn deploy_appearance(engine: &Engine, config: &Config) -> io::Result<()> {
    if config.shared.join("weasel.yaml").is_file()
        && !engine.deploy_config_file(c"weasel.yaml", c"config_version")
    {
        return Err(io::Error::other("librime could not deploy weasel.yaml"));
    }
    Ok(())
}

fn listen(mut waiting: Pipe, name: &[u16], tx: &Sender<Event>) -> io::Result<()> {
    for peer in 0.. {
        let connected = waiting.connect()?;
        let next = waiting.next(name)?;
        let pipe = std::mem::replace(&mut waiting, next);
        if connected {
            trace_connection(&format!("peer {peer:?} connected: {}", pipe.describe_client()));
            let tx = tx.clone();
            let peer_thread = thread::Builder::new()
                .name("rime-peer".into())
                .spawn(move || {
                    let result = serve(peer, &pipe, &tx);
                    let _ = tx.send(Event::Disconnected(peer));
                    if let Err(error) = result
                        && !matches!(
                            error.kind(),
                            io::ErrorKind::BrokenPipe | io::ErrorKind::NotConnected
                        )
                    {
                        log!(stderr, "Weasel Rust peer: {error}");
                    }
                })?;
            // The first key waits for a reply from this new thread while the pipe opens.
            unsafe { SetThreadPriority(peer_thread.as_raw_handle(), THREAD_PRIORITY_ABOVE_NORMAL) };
        }
    }
    Ok(())
}

/// With the same opt-in marker as the TIP trace, record every client that reaches the pipe. A
/// client that connects here but never types shows a TIP that loaded and then failed.
fn trace_connection(line: &str) {
    let Some(logs) = std::env::var_os("LOCALAPPDATA")
        .map(|root| std::path::PathBuf::from(root).join(r"WeaselRustLab\logs"))
    else {
        return;
    };
    if logs.join("tip-trace.on").is_file()
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join("server-connections.log"))
    {
        use std::io::Write;
        let _ = writeln!(file, "{} {line}", unsafe {
            windows_sys::Win32::System::SystemInformation::GetTickCount64()
        });
    }
}

fn serve(peer: Peer, pipe: &Pipe, tx: &Sender<Event>) -> io::Result<()> {
    let mut buffer = vec![0; MAX_MESSAGE];
    let (reply, rx) = mpsc::sync_channel(1);
    loop {
        let len = pipe.read(&mut buffer)?;
        let response = match decode_request(&buffer[..len]) {
            Ok(Request::Control { .. }) if !pipe.is_settings_client() => {
                log!(
                    stderr,
                    "Rejected control command from untrusted peer {peer}: {}",
                    pipe.describe_client()
                );
                Reply::Error("service commands must come from the Rust settings program".into())
            }
            Ok(request) => {
                tx.send(Event::Request(peer, request, reply.clone()))
                    .map_err(|_| io::Error::other("engine stopped"))?;
                rx.recv().map_err(|_| io::Error::other("engine stopped"))?
            }
            Err(_) => {
                log!(
                    stderr,
                    "Invalid request ({len} bytes) from peer {peer}: {}",
                    pipe.describe_client()
                );
                Reply::Error("invalid request".into())
            }
        };
        let result = pipe.write(&encode(&response)?);
        if matches!(response, Reply::Control(ControlResult::Stopping { .. })) {
            let acknowledgement = result.and_then(|()| pipe.flush());
            let _ = tx.send(Event::Shutdown);
            return acknowledgement;
        }
        result?;
    }
}

fn handle<'a>(
    engine: &'a Engine,
    frontend: Option<&mut RimeConfig<'_>>,
    colors: PanelColors,
    entry: Entry<'_, Peer, Connected<'a>>,
    request: Request,
) -> io::Result<Frame> {
    let discard_commit = matches!(request, Request::Clear | Request::Disarm);
    let (session, handled) = match (entry, request) {
        (Entry::Vacant(entry), Request::Open { application }) => {
            let application = application.to_lowercase();
            let invalid_app =
                || io::Error::new(io::ErrorKind::InvalidInput, "invalid client application");
            if application.contains(['/', '\\']) {
                return Err(invalid_app());
            }
            let application = CString::new(application).map_err(|_| invalid_app())?;
            let session = FrontendSession::open(engine, &application, frontend)?;
            let peer = entry.insert(Connected {
                application,
                session: Some(session),
                saved_mode: None,
            });
            (peer.session.as_mut().expect("session just opened"), false)
        }
        (Entry::Occupied(_), Request::Open { .. }) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "session already open",
            ));
        }
        (Entry::Vacant(_), _) => {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "open a session first",
            ));
        }
        (Entry::Occupied(entry), request) => {
            let peer = entry.into_mut();
            if peer.session.is_none() {
                let mut session = FrontendSession::open(engine, &peer.application, frontend)?;
                session.refresh_schema();
                if let Some(ascii_mode) = peer.saved_mode.take() {
                    session.engine.set_option(c"ascii_mode", ascii_mode);
                }
                peer.session = Some(session);
            }
            let session = peer.session.as_mut().expect("connected peer has a session");
            let handled = match request {
                Request::Key { keysym, modifiers } => {
                    session.engine.process_key(KeyEvent { keysym, modifiers })
                }
                Request::Select { index } => session.engine.select_candidate(index),
                Request::Page { backward } => session.engine.change_page(backward),
                Request::Disarm => {
                    disarm(&mut session.engine);
                    false
                }
                Request::Clear => {
                    disarm(&mut session.engine);
                    session.engine.clear();
                    true
                }
                Request::Open { .. } | Request::Control { .. } => unreachable!(),
            };
            (session, handled)
        }
    };
    // A Shift release can switch mode and commit text even if Rime returns unhandled.
    session.refresh_schema();
    let commit = session.engine.take_commit()?.filter(|_| !discard_commit);
    let snapshot = session.engine.snapshot()?;
    session.composing = snapshot.composition.is_some();
    Ok(Frame {
        handled,
        ascii_mode: session.engine.is_ascii(),
        commit,
        composition: snapshot.composition.map(|composition| Composition {
            preedit: composition.preedit,
            caret: composition.caret,
            selection: composition.selection,
            inline: session.inline,
        }),
        menu: snapshot.page.map(|page| Menu {
            number: page.number,
            highlight: page.highlight,
            is_last: page.is_last,
            candidates: page
                .candidates
                .into_iter()
                .map(|candidate| Candidate {
                    label: session.label_format.replace("%s", &candidate.label),
                    text: candidate.text,
                    comment: candidate.comment,
                })
                .collect(),
        }),
        colors,
    })
}

fn disarm(session: &mut Session<'_>) {
    // A release of NoSymbol with two modifiers disarms librime's pending solo
    // modifier tap without toggling ASCII mode or processing a Caps Lock key.
    session.process_key(KeyEvent {
        keysym: 0,
        modifiers: KeyEvent::SHIFT | KeyEvent::CONTROL | KeyEvent::RELEASE,
    });
}

#[cfg(test)]
mod tests {
    use super::{Health, Repair, StartupRedeploy, local_timestamp, startup_redeploy_plan};
    use crate::data::Config;
    use crate::deploy::{changed_sources, last_build_time};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use weasel_rime_engine::DataMode;

    #[test]
    fn startup_redeploy_never_blocks_an_open_pipe() {
        assert_eq!(
            startup_redeploy_plan(false, false, DataMode::AlreadyDeployed),
            StartupRedeploy::BeforePipe
        );
        assert_eq!(
            startup_redeploy_plan(false, true, DataMode::AlreadyDeployed),
            StartupRedeploy::BeforePipe
        );
        assert_eq!(
            startup_redeploy_plan(true, true, DataMode::AlreadyDeployed),
            StartupRedeploy::BackgroundStaged
        );
        assert_eq!(
            startup_redeploy_plan(true, true, DataMode::Deploy),
            StartupRedeploy::None
        );
        assert_eq!(
            startup_redeploy_plan(true, false, DataMode::AlreadyDeployed),
            StartupRedeploy::None
        );
    }

    #[test]
    fn timestamp_has_expected_format() {
        let ts = local_timestamp();
        assert_eq!(ts.len(), 23);
        assert_eq!(&ts[4..5], "-");
        assert_eq!(&ts[7..8], "-");
        assert_eq!(&ts[10..11], " ");
        assert_eq!(&ts[13..14], ":");
        assert_eq!(&ts[16..17], ":");
        assert_eq!(&ts[19..20], ".");
    }

    fn lose_letters(health: &mut Health) -> Option<Repair> {
        (0..Health::MISSES)
            .map(|_| health.observe(true, true))
            .last()
            .flatten()
    }

    #[test]
    fn reopens_the_session_before_redeploying() {
        let mut health = Health::default();
        for _ in 1..Health::MISSES {
            assert_eq!(health.observe(true, true), None);
        }
        // A letter that reaches Chinese input means the engine works; start counting again.
        assert_eq!(health.observe(true, false), None);
        assert_eq!(lose_letters(&mut health), Some(Repair::Session));
        assert_eq!(lose_letters(&mut health), Some(Repair::Redeploy));
        // Only consecutive failures escalate: a working reopened session settles it.
        assert_eq!(lose_letters(&mut health), Some(Repair::Session));
        assert_eq!(health.observe(true, false), None);
        assert_eq!(lose_letters(&mut health), Some(Repair::Session));

        // Once a background redeploy starts, repeated misses honor the cooldown instead of
        // spawning duplicate concurrent builds.
        health.begin_redeploy();
        assert_eq!(lose_letters(&mut health), Some(Repair::Session));
        assert_eq!(lose_letters(&mut health), None);
    }

    #[test]
    fn only_edited_sources_require_a_rebuild() {
        let root = std::env::temp_dir().join(format!("weasel-sources-{}", std::process::id()));
        let config = Config {
            dll: root.join("rime.dll"),
            shared: root.join("shared"),
            user: root.join("user"),
            mode: DataMode::AlreadyDeployed,
        };
        for directory in [r"shared", r"user\build", r"user\lua", r"user\bo_mixin.userdb"] {
            std::fs::create_dir_all(root.join(directory)).unwrap();
        }
        let script = root.join(r"user\lua\rime.lua");
        std::fs::write(&script, "").unwrap();
        let built = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 1;
        std::fs::write(
            root.join(r"user\user.yaml"),
            format!("var:\n  last_build_time: {built}\n"),
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        for own in [r"user\build\bo_mixin1.prism.bin", r"user\bo_mixin.userdb\000001.log"] {
            std::fs::write(root.join(own), "").unwrap();
        }
        let deployed_at = last_build_time(&config).unwrap();
        assert!(changed_sources(&config, deployed_at).is_empty());
        // Copying a file over a source keeps the copy's older modification time.
        std::fs::write(&script, "-- replaced").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&script)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(built - 3600))
            .unwrap();
        let changes = changed_sources(&config, deployed_at);
        assert!(changes.names.contains("rime.lua") && !changes.listing);
        std::fs::remove_dir_all(root).unwrap();
    }
}
