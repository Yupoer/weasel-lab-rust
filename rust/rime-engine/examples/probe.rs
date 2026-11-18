use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

use weasel_rime_engine::{DataMode, Engine, KeyEvent};

const SHIFT_L: i32 = 0xffe1;

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [dll, run_dir] = &args[..] else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: probe <absolute-rime.dll> <new-run-directory>",
        ));
    };
    let root = env::current_dir()?.join(run_dir);
    fs::create_dir(&root)?;
    let shared = root.join("shared");
    let user = root.join("user");
    fs::create_dir(&shared)?;
    fs::create_dir(&user)?;
    fs::write(
        shared.join("default.yaml"),
        "config_version: '1.0'\nschema_list:\n  - schema: rust_probe_noop\n  - schema: rust_probe_commit\n",
    )?;
    fs::write(
        shared.join("rust_probe.dict.yaml"),
        include_str!("fixtures/rust_probe.dict.yaml"),
    )?;
    fs::write(user.join("rime.lua"), include_str!("fixtures/rime.lua"))?;
    for (name, style) in [
        ("rust_probe_noop", "noop"),
        ("rust_probe_commit", "commit_text"),
    ] {
        let yaml = include_str!("fixtures/probe.schema.yaml")
            .replace("SCHEMA_ID", name)
            .replace("SHIFT_STYLE", style);
        fs::write(shared.join(format!("{name}.schema.yaml")), yaml)?;
    }

    let engine = unsafe { Engine::open(&PathBuf::from(dll), &shared, &user, DataMode::Deploy)? };
    println!("librime {}", engine.version()?);
    assert_eq!(engine.version()?, "1.17.0", "unexpected librime build");
    let mut old = engine.create_session()?;
    assert!(old.select_schema(c"rust_probe_commit"));
    assert!(!old.is_ascii());
    old.process_key(KeyEvent {
        keysym: SHIFT_L,
        modifiers: KeyEvent::SHIFT,
    });
    old.process_key(KeyEvent {
        keysym: SHIFT_L,
        modifiers: KeyEvent::RELEASE,
    });
    assert!(
        old.is_ascii(),
        "commit_text must switch the Rime session to ASCII"
    );
    assert!(!old.process_key(KeyEvent {
        keysym: i32::from(b'a'),
        modifiers: 0
    }));
    assert!(old.take_commit()?.is_none());
    println!("Shift commit_text enabled internal ASCII; Latin input passed through");

    let mut session = engine.create_session()?;
    assert!(session.select_schema(c"rust_probe_noop"));
    session.process_key(KeyEvent {
        keysym: SHIFT_L,
        modifiers: KeyEvent::SHIFT,
    });
    session.process_key(KeyEvent {
        keysym: SHIFT_L,
        modifiers: KeyEvent::RELEASE,
    });
    assert!(
        !session.is_ascii(),
        "noop must leave the Rime session in Chinese mode"
    );
    for key in b"18" {
        assert!(session.process_key(KeyEvent {
            keysym: i32::from(*key),
            modifiers: 0
        }));
    }
    let snapshot = session.snapshot()?;
    let composition = snapshot.composition.expect("Bopomofo preedit for 18");
    assert_eq!(composition.preedit, "ㄅㄚ");
    assert_eq!(composition.caret, "ㄅㄚ".len());
    let candidates = snapshot.page.expect("candidates for 18").candidates;
    assert!(
        candidates.iter().any(|c| c.text == "八"),
        "dictionary candidate: {candidates:?}"
    );
    let lua_index = candidates
        .iter()
        .position(|c| c.text == "巴" && c.comment == "fixture Lua")
        .expect("Lua translator candidate");
    assert!(session.select_candidate(lua_index));
    assert_eq!(session.take_commit()?.as_deref(), Some("巴"));
    assert_eq!(
        session.take_commit()?,
        None,
        "the commit can be taken only once"
    );
    assert!(session.snapshot()?.composition.is_none());
    println!(
        "Shift noop kept Chinese; 18 → ㄅㄚ; dictionary 八; Lua 巴; selection committed 巴 once"
    );
    println!("fixture data: {}", root.display());
    Ok(())
}
