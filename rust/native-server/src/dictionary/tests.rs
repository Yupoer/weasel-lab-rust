use super::*;
use weasel_rime_engine::DataMode;

#[test]
#[ignore = "requires the pinned x64 DLL, set WEASEL_TEST_RIME_DLL"]
fn dictionary_round_trip_stays_in_the_rust_stage() -> io::Result<()> {
    let dll = std::env::var_os("WEASEL_TEST_RIME_DLL")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("set WEASEL_TEST_RIME_DLL to the trusted DLL"))?;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("dictionary-smoke-{}", std::process::id()));
    fs::create_dir(&fixture)?;
    let config = data::Config {
        dll,
        shared: fixture.join("shared"),
        user: fixture.join("user"),
        mode: DataMode::AlreadyDeployed,
    };
    fs::create_dir(&config.shared)?;
    fs::create_dir(&config.user)?;
    let installation = config.user.join("installation.yaml");
    fs::write(&installation, "installation_id: dictionary-probe\n")?;

    let engine = unsafe { Engine::open(&config.dll, &config.shared, &config.user, config.mode) }?;
    let execute = |action| execute(&engine, &config, action);
    let select = || "synthetic".to_owned();
    let incoming = fixture.join("initial.userdb.txt");
    let incoming_path = incoming.to_string_lossy().into_owned();
    fs::write(
        &incoming,
        "# Rime user dictionary\n#@/db_name\tsynthetic.userdb\n#@/db_type\tuserdb\n#@/tick\t4\na\t原有詞\tc=5 d=0.7 t=4\n",
    )?;
    assert!(matches!(
        execute(DictionaryAction::Restore {
            path: incoming_path.clone()
        })?,
        ControlResult::Done
    ));
    assert!(matches!(
        execute(DictionaryAction::List)?,
        ControlResult::DictionaryNames(names) if names == [select()]
    ));

    let table = fixture.join("more.tsv");
    fs::write(&table, "新增詞\tb\t4\n")?;
    let table = table.to_string_lossy().into_owned();
    assert!(matches!(
        execute(DictionaryAction::Import {
            dictionary: select(),
            path: table
        })?,
        ControlResult::Entries(1)
    ));
    let ControlResult::File(snapshot) = execute(DictionaryAction::Backup {
        dictionary: select(),
    })?
    else {
        panic!("backup did not return a file");
    };
    assert!(Path::new(&snapshot).starts_with(config.user.join("sync").join("dictionary-probe")));
    verify_sync_location(&engine, &config)?;
    engine.sync_user_data()?;

    fs::rename(
        config.user.join("synthetic.userdb"),
        fixture.join("before-restore.userdb"),
    )?;
    execute(DictionaryAction::Restore { path: snapshot })?;
    let exported = fixture.join("export.tsv");
    assert!(matches!(
        execute(DictionaryAction::Export {
            dictionary: select(),
            path: exported.to_string_lossy().into_owned(),
        })?,
        ControlResult::Entries(2)
    ));
    let contents = fs::read_to_string(&exported)?;
    assert!(contents.contains("原有詞\ta\t5") && contents.contains("新增詞\tb\t4"));

    let existing = fixture.join("existing.txt");
    let linked = fixture.join("linked.tsv");
    fs::write(&existing, "preserve me")?;
    fs::hard_link(&existing, &linked)?;
    assert!(
        execute(DictionaryAction::Export {
            dictionary: select(),
            path: linked.to_string_lossy().into_owned(),
        })
        .is_err()
    );
    assert_eq!(fs::read_to_string(existing)?, "preserve me");

    fs::write(
        &incoming,
        "#@/db_name\t../escaped\n#@/db_type\tuserdb\na\t不可匯入\tc=1\n",
    )?;
    assert!(
        execute(DictionaryAction::Restore {
            path: incoming_path
        })
        .is_err()
    );
    assert!(!fixture.join("escaped.userdb").exists());

    let peer = config.user.join("sync").join("peer");
    fs::create_dir(&peer)?;
    fs::copy(&incoming, peer.join("synthetic.userdb.txt"))?;
    assert!(verify_sync_location(&engine, &config).is_err());

    let foreign = fixture.join("external-sync");
    fs::write(
        &installation,
        format!(
            "installation_id: dictionary-probe\nsync_dir: '{}'\n",
            foreign.display().to_string().replace('\'', "''"),
        ),
    )?;
    assert!(
        execute(DictionaryAction::Backup {
            dictionary: select()
        })
        .is_err()
    );
    assert!(!foreign.exists());
    println!(
        "Synthetic dictionary round trip and isolation fixture: {}",
        fixture.display()
    );
    Ok(())
}

#[test]
fn a_bundle_splits_into_its_dictionaries() -> io::Result<()> {
    let first = "# Rime user dictionary\r\n#@/db_name\tbo_mixin\r\n#@/db_type\tuserdb\r\nni3 \t你\tc=1 d=1 t=1\r\n";
    let second = "# Rime user dictionary\r\n#@/db_name\tjpnin1\r\n#@/db_type\tuserdb\r\nka \tか\tc=1 d=1 t=1\r\n";
    let bundle = format!("{first}{second}");
    let parts = split_snapshots(&bundle);
    assert_eq!(parts, [first, second]);
    let names: Vec<_> = parts
        .iter()
        .map(|part| snapshot_name(part).map(|name| name.0))
        .collect::<io::Result<_>>()?;
    assert_eq!(names, ["bo_mixin", "jpnin1"]);
    assert_eq!(split_snapshots(first), [first], "a single snapshot imports as is");
    assert!(split_snapshots("ni3\t你\n").is_empty(), "a text table is not a bundle");
    Ok(())
}
