use std::collections::{HashMap, hash_map::Entry};
use std::ffi::{CStr, CString};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::sync::mpsc::{self, Sender, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use weasel_native_protocol::{
    Candidate, Composition, ControlAction, ControlResult, DictionaryAction, Frame, MAX_MESSAGE,
    Menu, PanelColors, Reply, Request, decode_request, encode, pipe_name,
};
use weasel_rime_engine::settings::INLINE_PREEDIT_CHOICE;
use weasel_rime_engine::{Config as RimeConfig, DataMode, Engine, KeyEvent, Session};
use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};

use crate::data::{Config, installed_root};
use crate::deploy::stabilize_shared_config_times;
use crate::dictionary;
use crate::frontend::{self, INLINE, LABEL_FORMAT};
use crate::pipe::Pipe;
use crate::staged_settings;

type Peer = usize;

struct Connected<'a> {
    application: CString,
    session: Option<FrontendSession<'a>>,
    saved_mode: Option<bool>,
}

fn close_engine_sessions(peers: &mut HashMap<Peer, Connected<'_>>) {
    for peer in peers.values_mut() {
        peer.session = None;
        peer.saved_mode = None;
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

pub(crate) fn run(config: Config) -> io::Result<()> {
    let name = pipe_name()?;
    let first = Pipe::first(&name).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("could not reserve the Weasel Rust pipe: {error}"),
        )
    })?;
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
                eprintln!("Weasel Rust tray: {error}");
                None
            }
        }
    } else {
        None
    };

    let mut sessions = HashMap::new();
    let mut pending_settings = None;
    // `_` keeps the engine's lifetime; a `'_` here would ask for any lifetime instead.
    let redeploy = |sessions: &mut HashMap<Peer, _>,
                    frontend: &mut Option<_>,
                    colors: &mut PanelColors| {
        close_engine_sessions(sessions);
        drop(frontend.take());
        let result = (|| {
            stabilize_shared_config_times(&config.shared)?;
            engine.redeploy()?;
            deploy_appearance(&engine, &config)
        })();
        *frontend = read_frontend();
        *colors = frontend
            .as_mut()
            .map_or_else(PanelColors::default, frontend::palette);
        result
    };
    let mut health = Health::default();
    if !schema_loaded(&engine) {
        let result = redeploy(&mut sessions, &mut frontend, &mut colors);
        health.record("輸入法啟動時沒有載入輸入方案", result);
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
                        ControlAction::Redeploy => {
                            redeploy(&mut sessions, &mut frontend, &mut colors)
                                .map(|()| ControlResult::Done)
                        }
                        ControlAction::Sync => {
                            close_engine_sessions(&mut sessions);
                            dictionary::verify_sync_location(&engine, &config)
                                .and_then(|()| engine.sync_user_data())
                                .map(|()| ControlResult::Done)
                        }
                        ControlAction::Dictionary(action) => {
                            if !matches!(action, DictionaryAction::List) {
                                close_engine_sessions(&mut sessions);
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
                let letter = matches!(request, Request::Key { keysym, modifiers: 0 } if (0x61..=0x7a).contains(&keysym));
                let reply_value = match handle(
                    &engine,
                    frontend.as_mut(),
                    colors,
                    sessions.entry(peer),
                    request,
                ) {
                    Ok(frame) => Reply::Input(frame),
                    Err(error) => Reply::Error(error.to_string()),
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
                let _ = reply.send(reply_value);
                // The key has been answered; a repair only delays the keys after it.
                if letter && health.observe(lost) {
                    let result = redeploy(&mut sessions, &mut frontend, &mut colors);
                    health.record("偵測到無法輸入中文", result);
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
                    SettingsReload::PreparedBuild(id) => staged_settings::publish(&config, id)?,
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
    }
    Ok(())
}

/// Watches for the "only English comes out" failure: in Chinese mode, plain lowercase letters that
/// librime neither handles, composes, nor commits. Every input schema takes those keys.
#[derive(Default)]
struct Health {
    misses: u32,
    repaired: Option<Instant>,
    gave_up: bool,
}

impl Health {
    const MISSES: u32 = 5;
    const RETRY: Duration = Duration::from_secs(30 * 60);

    /// Counts one letter key. True once the failure is clear and an automatic repair is allowed.
    fn observe(&mut self, lost: bool) -> bool {
        self.misses = if lost { self.misses + 1 } else { 0 };
        if self.misses < Self::MISSES {
            return false;
        }
        self.misses = 0;
        if self.repaired.is_some_and(|at| at.elapsed() < Self::RETRY) {
            // Redeploying again would only repeat the same result; tell the user once instead.
            if !self.gave_up {
                self.gave_up = true;
                notify(
                    "自動重新部署後仍無法輸入中文。請重新啟動輸入法服務，或到「輸入法設定」的「維護」開啟 Log 資料夾查看原因。".into(),
                    true,
                );
            }
            return false;
        }
        true
    }

    fn record(&mut self, reason: &str, result: io::Result<()>) {
        self.repaired = Some(Instant::now());
        self.gave_up = false;
        match result {
            Ok(()) => {
                println!("Automatic redeploy: {reason}");
                notify(format!("{reason}，已自動重新部署。"), false);
            }
            Err(error) => {
                eprintln!("Automatic redeploy failed ({reason}): {error}");
                notify(format!("{reason}，自動重新部署失敗：{error}"), true);
            }
        }
    }
}

fn notify(text: String, error: bool) {
    // Without a resident tray icon the banner waits for Windows; keep that off the engine thread.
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
                        eprintln!("Weasel Rust peer: {error}");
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
                Reply::Error("service commands must come from the Rust settings program".into())
            }
            Ok(request) => {
                tx.send(Event::Request(peer, request, reply.clone()))
                    .map_err(|_| io::Error::other("engine stopped"))?;
                rx.recv().map_err(|_| io::Error::other("engine stopped"))?
            }
            Err(_) => Reply::Error("invalid request".into()),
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
    use super::Health;

    #[test]
    fn repairs_only_after_consecutive_lost_letters() {
        let mut health = Health::default();
        for _ in 1..Health::MISSES {
            assert!(!health.observe(true));
        }
        // A letter that reaches Chinese input means the engine works; start counting again.
        assert!(!health.observe(false));
        for _ in 1..Health::MISSES {
            assert!(!health.observe(true));
        }
        assert!(health.observe(true));
    }
}
