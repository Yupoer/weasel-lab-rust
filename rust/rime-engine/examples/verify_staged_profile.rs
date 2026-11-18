use std::path::PathBuf;
use weasel_rime_engine::{DataMode, Engine, KeyEvent};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [dll, root] = args.as_slice() else {
        return Err("usage: verify_staged_profile <rime.dll> <owned staged data root>".into());
    };
    assert_eq!(
        std::fs::read_to_string(root.join(".weasel-rust-owner"))?.trim(),
        "weasel-rust-v1"
    );
    let engine = unsafe {
        Engine::open(
            dll,
            &root.join("shared"),
            &root.join("user"),
            DataMode::Deploy,
        )?
    };
    let mut session = engine.create_session()?;
    assert!(
        !session.is_ascii(),
        "the staged schema must start in Chinese"
    );
    for keysym in [b'1', b'8'] {
        assert!(session.process_key(KeyEvent {
            keysym: keysym.into(),
            modifiers: 0
        }));
    }
    let snapshot = session.snapshot()?;
    let composition = snapshot.composition.ok_or("Rime did not produce preedit")?;
    assert!(
        composition.preedit.contains('ㄅ'),
        "the staged schema must produce Zhuyin"
    );
    let candidates = snapshot.page.map_or(0, |page| page.candidates.len());
    assert!(
        candidates > 0,
        "the staged dictionaries must produce candidates"
    );
    session.clear();
    for (keysym, expected) in [(0xffe1, true), (0xffe2, false)] {
        session.process_key(KeyEvent {
            keysym,
            modifiers: KeyEvent::SHIFT,
        });
        session.process_key(KeyEvent {
            keysym,
            modifiers: KeyEvent::RELEASE,
        });
        assert_eq!(session.is_ascii(), expected, "Shift mode did not change");
    }
    println!(
        "librime={} zhuyin=ok candidates={candidates} left_shift_ascii=ok right_shift_chinese=ok",
        engine.version()?
    );
    Ok(())
}
