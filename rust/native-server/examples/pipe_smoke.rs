#[cfg(windows)]
fn main() -> std::io::Result<()> {
    windows::run()
}

#[cfg(not(windows))]
fn main() {
    panic!("the pipe smoke test requires Windows");
}

#[cfg(windows)]
mod windows {
    use std::env;
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, BufRead, BufReader, Read, Write};
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::ptr;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, UNIX_EPOCH};

    use weasel_native_protocol::{
        Frame, MAX_MESSAGE, Reply, Request, decode_reply, encode, pipe_name,
    };
    use weasel_rime_engine::KeyEvent;
    use weasel_rime_engine::settings::Settings;
    use windows_sys::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
    use windows_sys::Win32::System::Pipes::{
        GetNamedPipeServerProcessId, PIPE_READMODE_MESSAGE, SetNamedPipeHandleState,
    };

    const SHIFT_L: i32 = 0xffe1;
    const SHIFT_R: i32 = 0xffe2;
    const APP: &str = "pipe-smoke.exe";

    pub fn run() -> io::Result<()> {
        let args: Vec<_> = env::args_os().skip(1).collect();
        let [bin, dll, root] = &args[..] else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "usage: pipe_smoke <server exe> <absolute trusted rime.dll> <new data directory>",
            ));
        };
        let root = env::current_dir()?.join(root);
        seed(&root)?;
        let mut server = Server(
            Command::new(bin)
                .args([
                    Path::new("--data-root"),
                    &root,
                    Path::new("--rime-dll"),
                    Path::new(dll),
                    Path::new("--deploy"),
                ])
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let (ready, output) = mpsc::sync_channel(1);
        let stdout = server.0.stdout.take().expect("piped stdout");
        thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = ready.send(result);
        });
        let line = output
            .recv_timeout(Duration::from_secs(30))
            .map_err(io::Error::other)??;
        assert_eq!(line.trim(), "Weasel Rust server ready (librime 1.17.0)");
        println!("{}", line.trim());

        {
            let mut app_option = Peer::connect(server.0.id())?;
            let opened = app_option.open("ASCII-fixture.EXE")?;
            assert!(opened.ascii_mode, "the deployed app option starts in ASCII");
        }
        let mut first = Peer::connect(server.0.id())?;
        let open = first.open(APP)?;
        assert!(!open.ascii_mode && open.composition.is_none());

        first.key(SHIFT_L, KeyEvent::SHIFT)?;
        first.key(i32::from(b'X'), KeyEvent::SHIFT)?;
        assert!(!first.key(SHIFT_L, KeyEvent::RELEASE)?.ascii_mode);

        first.key(SHIFT_L, KeyEvent::SHIFT)?;
        first.command(Request::Clear)?;
        assert!(!first.key(SHIFT_L, KeyEvent::RELEASE)?.ascii_mode);

        let pre_shift = first.compose()?;
        first.key(SHIFT_L, KeyEvent::SHIFT)?;
        let disarmed = first.command(Request::Disarm)?;
        assert!(!disarmed.handled && !disarmed.ascii_mode && disarmed.commit.is_none());
        assert_eq!(disarmed.composition, pre_shift.composition);
        assert_eq!(disarmed.menu, pre_shift.menu);
        assert!(!first.key(SHIFT_L, KeyEvent::RELEASE)?.ascii_mode);

        first.key(SHIFT_L, KeyEvent::SHIFT)?;
        let shifted = first.key(SHIFT_L, KeyEvent::RELEASE)?;
        let pre_shift_menu = pre_shift.menu.expect("candidate page before Shift");
        let expected = &pre_shift_menu.candidates[pre_shift_menu.highlight].text;
        assert!(!shifted.handled && shifted.ascii_mode && shifted.composition.is_none());
        assert_eq!(shifted.commit.as_deref(), Some(expected.as_str()));
        let latin = first.key(i32::from(b'a'), 0)?;
        assert!(!latin.handled && latin.ascii_mode && latin.commit.is_none());
        assert!(first.command(Request::Clear)?.ascii_mode);
        println!(
            "Left Shift committed {expected} on an unhandled release; ASCII passed through; disarm preserved composition despite the Caps binding"
        );

        {
            let mut second = Peer::connect(server.0.id())?;
            assert!(!second.open(APP)?.ascii_mode);
            let composed = second.compose()?;
            let preedit = composed.composition.expect("Bopomofo preedit");
            assert!(composed.handled && !composed.ascii_mode);
            assert!(preedit.preedit.starts_with("ㄅㄚ"));

            let first_page = composed.menu.expect("first candidate page");
            let second_page = second
                .command(Request::Page { backward: false })?
                .menu
                .expect("next candidate page");
            let back = second
                .command(Request::Page { backward: true })?
                .menu
                .expect("previous candidate page");
            assert_eq!(first_page.number, 0);
            assert!(!first_page.is_last);
            assert_eq!(second_page.number, 1);
            assert!(second_page.is_last);
            assert_eq!(first_page, back);
            let mut candidates = [&first_page.candidates[0], &second_page.candidates[0]];
            candidates.sort_by_key(|candidate| candidate.text.as_str());
            assert_eq!(candidates[0].text, "八");
            assert_eq!(candidates[1].text, "巴");
            assert_eq!(candidates[1].comment, "fixture Lua");
            if first_page.candidates[0].text != "巴" {
                second.command(Request::Page { backward: false })?;
            }
            let selected = second.command(Request::Select { index: 0 })?;
            assert!(selected.handled && selected.composition.is_none() && selected.menu.is_none());
            assert_eq!(selected.commit.as_deref(), Some("巴"));
            assert!(second.command(Request::Clear)?.commit.is_none());

            second.key(SHIFT_R, KeyEvent::SHIFT)?;
            assert!(second.key(SHIFT_R, KeyEvent::RELEASE)?.ascii_mode);
            second.key(SHIFT_R, KeyEvent::SHIFT)?;
            assert!(!second.key(SHIFT_R, KeyEvent::RELEASE)?.ascii_mode);
            second.compose()?;
        }

        assert!(first.key(i32::from(b'a'), 0)?.ascii_mode);
        let mut replacement = Peer::connect(server.0.id())?;
        let opened = replacement.open(APP)?;
        assert!(!opened.ascii_mode && opened.composition.is_none() && opened.menu.is_none());
        println!(
            "Right Shift toggled independently; 18 produced ㄅㄚ, dictionary 八 and Lua 巴; paging and selection committed 巴 once; reconnect started clean"
        );

        let shared = root.join("shared");
        let user = root.join("user");
        let settings = unsafe { Settings::open(Path::new(dll), &shared, &user) }?;
        let added_schema = user.join("build/rust_probe_alt.schema.yaml");
        assert!(!added_schema.exists());
        assert_eq!(
            settings
                .schemas
                .iter()
                .map(|schema| (schema.choice.id.as_str(), schema.enabled))
                .collect::<Vec<_>>(),
            [("rust_probe", true), ("rust_probe_alt", false)],
        );
        assert_eq!(settings.color_scheme.as_deref(), Some("fixture_light"));
        assert_eq!(opened.colors.background, 0xeceeee);
        let dark = settings
            .schemes
            .iter()
            .position(|scheme| scheme.id == "fixture_dark")
            .expect("dark preset");
        let redeploy = || {
            let status = Command::new(bin)
                .args([
                    Path::new("--redeploy"),
                    Path::new("--data-root"),
                    &root,
                    Path::new("--rime-dll"),
                    Path::new(dll),
                ])
                .status()?;
            if !status.success() {
                return Err(io::Error::other(format!("redeploy exited {status}")));
            }
            Ok(())
        };
        settings.apply(&[true, true], Some(dark), Some(true), |_| redeploy())?;
        assert!(added_schema.is_file());
        let first = replacement.key(b'1'.into(), 0)?;
        assert!(
            first.handled && first.composition.is_some(),
            "an already connected app must keep its first key after deploying"
        );
        assert_eq!(first.colors.background, 0x224466);
        assert!(first.composition.expect("pending text").inline);

        drop(settings);
        let settings = unsafe { Settings::open(Path::new(dll), &shared, &user) }?;
        assert!(
            settings.inline_preedit,
            "the inline preference survived reopening settings"
        );
        settings.apply(&[true, true], None, Some(false), |_| redeploy())?;
        let first = replacement.key(b'1'.into(), 0)?;
        assert!(
            first.handled && !first.composition.expect("pending text").inline,
            "the explicit off choice must keep the whole composition outside the editor even for a legacy inline app override"
        );

        let mut ascii = Peer::connect(server.0.id())?;
        let input = ascii.open("ascii-fixture.exe")?;
        assert!(
            input.ascii_mode,
            "settings preserve the existing app override"
        );
        assert_eq!(input.colors.background, 0x224466);
        let mut normal = Peer::connect(server.0.id())?;
        assert!(!normal.open(APP)?.ascii_mode);
        normal.key(SHIFT_L, KeyEvent::SHIFT)?;
        assert!(normal.key(SHIFT_L, KeyEvent::RELEASE)?.ascii_mode);
        normal.key(SHIFT_R, KeyEvent::SHIFT)?;
        assert!(!normal.key(SHIFT_R, KeyEvent::RELEASE)?.ascii_mode);
        assert_eq!(normal.compose()?.colors.background, 0x224466);
        println!(
            "Settings and live palette persisted across deployment; inline can be turned on and off, including for an app override; an existing connection kept its first key and Shift bindings"
        );

        let schema = shared.join("rust_probe.schema.yaml");
        let seconds = fs::metadata(&schema)?
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        let edited_time = UNIX_EPOCH + Duration::from_secs(seconds + 2);
        let edited_schema = fs::read_to_string(&schema)?.replace("page_size: 1", "page_size: 3");
        fs::write(&schema, &edited_schema)?;
        File::options()
            .write(true)
            .open(&schema)?
            .set_modified(edited_time)?;
        let dictionary = shared.join("rust_probe.dict.yaml");
        writeln!(
            File::options().append(true).open(&dictionary)?,
            "爸\t18\t50"
        )?;
        let dictionary_time = fs::metadata(&dictionary)?.modified()?;
        redeploy()?;
        assert_eq!(fs::read_to_string(&schema)?, edited_schema);
        assert_eq!(
            fs::metadata(&schema)?.modified()?,
            edited_time + Duration::from_millis(500),
        );
        assert_eq!(fs::metadata(&dictionary)?.modified()?, dictionary_time);
        let page = normal.compose()?.menu.expect("new candidate page");
        assert!(
            page.candidates
                .iter()
                .any(|candidate| candidate.text == "爸")
        );
        assert!(page.candidates.len() >= 2);
        println!("Manual redeploy picked up the edited schema and dictionary");
        println!("fixture data: {}", root.display());
        Ok(())
    }

    fn seed(root: &Path) -> io::Result<()> {
        fs::create_dir(root)?;
        let shared = root.join("shared");
        let user = root.join("user");
        fs::create_dir(&shared)?;
        fs::create_dir(&user)?;
        fs::write(root.join(".weasel-rust-owner"), "weasel-rust-v1")?;
        fs::write(
            shared.join("default.yaml"),
            "config_version: '1.0'\nschema_list:\n  - schema: rust_probe\nascii_composer:\n  switch_key:\n    Shift_L: noop\n    Shift_R: noop\n    Caps_Lock: noop\n",
        )?;
        fs::write(
            user.join("default.custom.yaml"),
            "patch:\n  ascii_composer/switch_key/Shift_L: commit_text\n  ascii_composer/switch_key/Shift_R: commit_text\n  ascii_composer/switch_key/Caps_Lock: commit_code\n",
        )?;
        fs::write(
            shared.join("weasel.yaml"),
            "config_version: '1.0'\nstyle:\n  color_scheme: fixture_light\npreset_color_schemes:\n  fixture_light:\n    name: Light fixture\n    back_color: 0xeceeee\n  fixture_dark:\n    name: Dark fixture\n    back_color: 0x224466\n    text_color: 0xffffff\n",
        )?;
        fs::write(
            user.join("weasel.custom.yaml"),
            "patch:\n  app_options/ascii-fixture.exe/ascii_mode: true\n  app_options/pipe-smoke.exe/inline_preedit: true\n",
        )?;
        // A checkout with CRLF endings (Windows core.autocrlf) must not defeat the multi-line replacement below.
        let schema = include_str!("../../rime-engine/examples/fixtures/probe.schema.yaml")
            .replace("\r\n", "\n")
            .replace("SCHEMA_ID", "rust_probe")
            .replace(
                "ascii_composer:\n  switch_key:\n    Shift_L: SHIFT_STYLE\n    Shift_R: noop\n",
                "menu:\n  page_size: 1\n",
            );
        fs::write(shared.join("rust_probe.schema.yaml"), &schema)?;
        let second = schema
            .replace("schema_id: rust_probe", "schema_id: rust_probe_alt")
            .replace("name: Rust probe", "name: Rust alternate probe");
        fs::write(shared.join("rust_probe_alt.schema.yaml"), second)?;
        fs::write(
            shared.join("rust_probe.dict.yaml"),
            include_str!("../../rime-engine/examples/fixtures/rust_probe.dict.yaml"),
        )?;
        let lua = include_str!("../../rime-engine/examples/fixtures/rime.lua")
            .replace("(input, segment)", "(input, segment, env)")
            .replace("if input == \"18\" then", "local context = env.engine.context\n    if input == \"18\" and context:get_property(\"client_app\") == \"pipe-smoke.exe\" and context:get_property(\"client_type\") == \"tsf\" then");
        fs::write(user.join("rime.lua"), lua)
    }

    struct Server(Child);

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    struct Peer(File);

    impl Peer {
        fn connect(server_pid: u32) -> io::Result<Self> {
            let name = pipe_name()?;
            let path = PathBuf::from(std::ffi::OsString::from_wide(&name[..name.len() - 1]));
            let pipe = OpenOptions::new()
                .read(true)
                .write(true)
                .security_qos_flags(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT)
                .open(path)?;
            let mut pid = 0;
            if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
                return Err(io::Error::last_os_error());
            }
            assert_eq!(pid, server_pid, "pipe belongs to the synthetic server");
            if unsafe {
                SetNamedPipeHandleState(
                    pipe.as_raw_handle(),
                    &PIPE_READMODE_MESSAGE,
                    ptr::null(),
                    ptr::null(),
                )
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(pipe))
        }

        fn open(&mut self, application: &str) -> io::Result<Frame> {
            self.command(Request::Open {
                application: application.into(),
            })
        }

        fn key(&mut self, keysym: i32, modifiers: i32) -> io::Result<Frame> {
            self.command(Request::Key { keysym, modifiers })
        }

        fn compose(&mut self) -> io::Result<Frame> {
            assert!(self.key(i32::from(b'1'), 0)?.handled);
            self.key(i32::from(b'8'), 0)
        }

        fn command(&mut self, request: Request) -> io::Result<Frame> {
            let message = encode(&request)?;
            assert_eq!(self.0.write(&message)?, message.len());
            let mut buffer = vec![0; MAX_MESSAGE];
            let size = self.0.read(&mut buffer)?;
            match decode_reply(&buffer[..size])? {
                Reply::Input(frame) => Ok(frame),
                Reply::Control(_) => Err(io::Error::other("unexpected control response")),
                Reply::Error(error) => Err(io::Error::other(error)),
            }
        }
    }
}
