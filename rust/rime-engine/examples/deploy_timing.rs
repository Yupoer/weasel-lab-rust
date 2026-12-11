//! Times `Engine::deploy_changes` against librime's full deploy on a copy of real data, and checks
//! that librime's own deploy afterwards finds nothing to rebuild.
//!
//! deploy_timing <rime.dll> <copied data root with shared and user>

use std::ffi::CString;
use std::fs;
use std::path::Path;
use std::time::{Instant, SystemTime};
use weasel_rime_engine::deploy::Changes;
use weasel_rime_engine::{DataMode, Engine, KeyEvent};

fn prisms(build: &Path) -> Vec<(String, SystemTime)> {
    let mut prisms: Vec<_> = fs::read_dir(build)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".prism.bin"))
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.metadata().unwrap().modified().unwrap(),
            )
        })
        .collect();
    prisms.sort();
    prisms
}

fn rebuilt(before: &[(String, SystemTime)], build: &Path) -> Vec<String> {
    prisms(build)
        .into_iter()
        .filter(|prism| !before.contains(prism))
        .map(|(name, _)| name)
        .collect()
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = std::path::absolute(&args[1])?;
    let (shared, user) = (root.join("shared"), root.join("user"));
    let build = user.join("build");
    let engine =
        unsafe { Engine::open(args[0].as_ref(), &shared, &user, DataMode::AlreadyDeployed)? };
    let t = Instant::now();
    engine.redeploy()?;
    println!("baseline full deploy {:?}", t.elapsed());

    let custom = user.join("bo_mixin2.custom.yaml");
    let scenarios: [(&str, &str, &dyn Fn()); 5] = [
        ("weasel.custom.yaml touched", "weasel.custom.yaml", &|| {
            let path = user.join("weasel.custom.yaml");
            fs::write(&path, fs::read(&path).unwrap()).unwrap();
        }),
        (
            "default.custom.yaml touched",
            "default.custom.yaml",
            &|| {
                let path = user.join("default.custom.yaml");
                fs::write(&path, fs::read(&path).unwrap()).unwrap();
            },
        ),
        (
            "bo_mixin2 key binding patched",
            "bo_mixin2.custom.yaml",
            &|| {
                fs::write(&custom, "patch:\n  \"key_binder/bindings/@before 0\": {accept: F9, send: Escape, when: composing}\n").unwrap();
            },
        ),
        (
            "bo_mixin2 spelling patched",
            "bo_mixin2.custom.yaml",
            &|| {
                fs::write(
                    &custom,
                    "patch:\n  \"speller/algebra/@before 0\": xform/^zzzz$/zzz/\n",
                )
                .unwrap();
            },
        ),
        (
            "imported dictionary rewritten",
            "terra_pinyin_onion_add.dict.yaml",
            &|| {
                let path = user.join("terra_pinyin_onion_add.dict.yaml");
                fs::write(&path, fs::read(&path).unwrap()).unwrap();
            },
        ),
    ];
    for (label, name, edit) in scenarios {
        edit();
        let before = prisms(&build);
        let changes = Changes {
            names: [name.to_owned()].into(),
            listing: false,
        };
        let t = Instant::now();
        let deployed = engine.deploy_changes(&shared, &user, &changes)?;
        let elapsed = t.elapsed();
        let ours = rebuilt(&before, &build);
        let before = prisms(&build);
        let t = Instant::now();
        engine.redeploy()?;
        println!(
            "{label}: {elapsed:?}, compiled {:?}, kept {:?}, prisms rebuilt {ours:?}; librime full deploy after {:?} rebuilt {:?}",
            deployed.compiled,
            deployed.kept,
            t.elapsed(),
            rebuilt(&before, &build),
        );
    }
    fs::remove_file(&custom)?;
    engine.deploy_changes(
        &shared,
        &user,
        &Changes {
            names: ["bo_mixin2.custom.yaml".into()].into(),
            listing: false,
        },
    )?;

    let mut session = engine.create_session()?;
    session.select_schema(&CString::new("bo_mixin2")?);
    for key in b"su3cl3" {
        session.process_key(KeyEvent {
            keysym: i32::from(*key),
            modifiers: 0,
        });
    }
    let page = session
        .snapshot()?
        .page
        .expect("candidates after deploy_changes");
    println!(
        "bo_mixin2 su3cl3 -> {:?}",
        page.candidates
            .iter()
            .take(3)
            .map(|c| &c.text)
            .collect::<Vec<_>>()
    );
    Ok(())
}
