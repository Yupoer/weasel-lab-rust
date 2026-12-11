//! Replays corpus.tsv through a Rime schema and reports first-candidate accuracy.
//! Each pass types every clause, scores the first candidate, then commits the
//! target by picking candidates the way a user corrects a wrong guess. Later
//! passes show what that learning changed.

use std::env;
use std::ffi::CString;
use std::fs;
use std::io;
use std::path::PathBuf;

use weasel_rime_engine::{DataMode, Engine, KeyEvent, Session};

fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(ca != cb)).min(row[j] + 1).min(above + 1);
            diagonal = above;
        }
    }
    row[b.len()]
}

fn type_keys(session: &mut Session, keys: &str) {
    for key in keys.bytes() {
        session.process_key(KeyEvent { keysym: i32::from(key), modifiers: 0 });
    }
}

/// Commits `target` by choosing, segment by segment, the candidate that is the
/// longest prefix of what is still missing. Returns false if no page offers one.
fn correct(session: &mut Session, target: &str) -> io::Result<bool> {
    let mut done = String::new();
    loop {
        let remaining = &target[done.len()..];
        let mut choice = None;
        for _ in 0..20 {
            let Some(page) = session.snapshot()?.page else { break };
            choice = page
                .candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.text.is_empty() && remaining.starts_with(&c.text))
                .max_by_key(|(_, c)| c.text.len())
                .map(|(i, c)| (i, c.text.clone()));
            if choice.is_some() || page.is_last || !session.change_page(false) {
                break;
            }
        }
        let Some((index, text)) = choice else {
            session.clear();
            return Ok(false);
        };
        session.select_candidate(index);
        done.push_str(&text);
        if let Some(commit) = session.take_commit()? {
            return Ok(commit == target);
        }
    }
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [dll, shared, user, corpus, schema, passes, mode, after] = &args[..] else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: accuracy <rime.dll> <shared-dir> <user-dir> <corpus.tsv> <schema> <passes> <deploy|deployed> <keys-after-each-clause|->",
        ));
    };
    let mode = match mode.as_str() {
        "deploy" => DataMode::Deploy,
        "deployed" => DataMode::AlreadyDeployed,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidInput, "mode is deploy or deployed")),
    };
    let corpus = fs::read_to_string(corpus)?;
    let clauses: Vec<(&str, &str)> = corpus.lines().filter_map(|l| l.split_once('\t')).collect();
    let engine = unsafe {
        Engine::open(&PathBuf::from(dll), &PathBuf::from(shared), &PathBuf::from(user), mode)?
    };
    let mut session = engine.create_session()?;
    assert!(session.select_schema(&CString::new(schema.as_str())?), "schema {schema} not found");

    for pass in 1..=passes.parse::<usize>().expect("passes is a number") {
        let (mut chars, mut wrong_chars, mut exact, mut uncorrectable) = (0, 0, 0, 0);
        for (target, keys) in &clauses {
            type_keys(&mut session, keys);
            let first = session.snapshot()?.page.and_then(|p| p.candidates.into_iter().next());
            let first = first.map(|c| c.text).unwrap_or_default();
            let expected: Vec<char> = target.chars().collect();
            let errors = distance(&first.chars().collect::<Vec<_>>(), &expected).min(expected.len());
            chars += expected.len();
            wrong_chars += errors;
            if errors == 0 {
                exact += 1;
            } else {
                println!("pass {pass} miss: {target} → {first}");
            }
            if !correct(&mut session, target)? {
                uncorrectable += 1;
                println!("pass {pass} uncorrectable: {target}");
            }
            if after != "-" {
                type_keys(&mut session, after);
                match session.take_commit()? {
                    None => println!("warning: typing {after} after a clause committed nothing"),
                    Some(text) if text != "，" => println!("warning: typing {after} committed {text:?}"),
                    Some(_) => {}
                }
            }
        }
        println!(
            "pass {pass}: char accuracy {:.2}% ({}/{chars}), exact clauses {exact}/{}, uncorrectable {uncorrectable}",
            100.0 * (chars - wrong_chars) as f64 / chars as f64,
            chars - wrong_chars,
            clauses.len(),
        );
    }
    Ok(())
}
