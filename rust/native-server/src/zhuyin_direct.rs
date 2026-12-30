use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

const DAQIAN_ALPHABET: &str = "1qaz2wsxedcrfv5tgbyhnujm8ik,9ol.0p;/-";
const FILTER_FILE: &str = "filter_weasel_zhuyin_direct.lua";
const FILTER_EXPORT: &str = "weasel_zhuyin_direct_filter";
const FILTER_COMPONENT: &str = "lua_filter@weasel_zhuyin_direct_filter";
const RIME_LUA_START: &str = "-- weasel-rust:zhuyin-direct:start";
const RIME_LUA_END: &str = "-- weasel-rust:zhuyin-direct:end";
const FILTER_PATCH_KEY: &str = "\"engine/filters/@after last\"";

const FILTER_LUA: &str = r#"-- Managed by Weasel Rust: surfaces direct toneless Bopomofo candidates on page 1.
local KEY_TO_BPMF = {
  ["1"] = "ㄅ", ["q"] = "ㄆ", ["a"] = "ㄇ", ["z"] = "ㄈ",
  ["2"] = "ㄉ", ["w"] = "ㄊ", ["s"] = "ㄋ", ["x"] = "ㄌ",
  ["e"] = "ㄍ", ["d"] = "ㄎ", ["c"] = "ㄏ",
  ["r"] = "ㄐ", ["f"] = "ㄑ", ["v"] = "ㄒ",
  ["5"] = "ㄓ", ["t"] = "ㄔ", ["g"] = "ㄕ", ["b"] = "ㄖ",
  ["y"] = "ㄗ", ["h"] = "ㄘ", ["n"] = "ㄙ",
  ["u"] = "ㄧ", ["j"] = "ㄨ", ["m"] = "ㄩ",
  ["8"] = "ㄚ", ["i"] = "ㄛ", ["k"] = "ㄜ", [","] = "ㄝ",
  ["9"] = "ㄞ", ["o"] = "ㄟ", ["l"] = "ㄠ", ["."] = "ㄡ",
  ["0"] = "ㄢ", ["p"] = "ㄣ", [";"] = "ㄤ", ["/"] = "ㄥ",
  ["-"] = "ㄦ",
}

local MAX_DIRECT_LEN = 4
local INSERT_SLOT = 4

local function decode_zhuyin(raw)
  local len = #raw
  if len < 1 or len > MAX_DIRECT_LEN then
    return nil
  end
  local out = {}
  for i = 1, len do
    local sym = KEY_TO_BPMF[raw:sub(i, i)]
    if not sym then
      return nil
    end
    out[i] = sym
  end
  return table.concat(out)
end

local function filter(input, env)
  local context = env and env.engine and env.engine.context
  if not context then
    for cand in input:iter() do yield(cand) end
    return
  end
  local comp = context.composition
  if not comp or comp:empty() then
    for cand in input:iter() do yield(cand) end
    return
  end
  local seg = comp:back()
  if not seg or not seg:has_tag("abc") then
    for cand in input:iter() do yield(cand) end
    return
  end
  local raw = context.input:sub(seg.start + 1, seg._end)
  local zhuyin = decode_zhuyin(raw)
  if not zhuyin then
    for cand in input:iter() do yield(cand) end
    return
  end

  local page_size = env.engine.schema.page_size or 8
  if page_size < 2 then
    page_size = 2
  end
  local target_slot = INSERT_SLOT
  if target_slot > page_size then
    target_slot = page_size
  end

  local buffered = {}
  local already_on_page = false
  for cand in input:iter() do
    if cand.text == zhuyin then
      already_on_page = true
    end
    buffered[#buffered + 1] = cand
    if #buffered >= page_size then
      break
    end
  end

  if already_on_page then
    for i = 1, #buffered do
      yield(buffered[i])
    end
    for cand in input:iter() do
      yield(cand)
    end
    return
  end

  local direct = Candidate("zhuyin_direct", seg.start, seg._end, zhuyin, "")
  if buffered[1] and buffered[1].preedit and buffered[1].preedit ~= "" then
    direct.preedit = buffered[1].preedit
  else
    direct.preedit = zhuyin
  end
  local pos = target_slot
  if pos > #buffered + 1 then
    pos = #buffered + 1
  end
  table.insert(buffered, pos, direct)

  for i = 1, #buffered do
    yield(buffered[i])
  end
  for cand in input:iter() do
    if cand.text ~= zhuyin then
      yield(cand)
    end
  end
end

return filter
"#;

/// Idempotently installs the direct-Bopomofo Lua filter and wires it into every Daqian Bopomofo
/// schema found in `shared` or `user`. Returns `true` if any file was created or updated.
pub(crate) fn ensure_installed(shared: &Path, user: &Path) -> io::Result<bool> {
    let schemas = discover_bopomofo_schemas(shared, user)?;
    if schemas.is_empty() {
        return Ok(false);
    }

    let mut changed = false;

    let lua_dir = user.join("lua");
    fs::create_dir_all(&lua_dir)?;
    let filter_path = lua_dir.join(FILTER_FILE);
    if fs::read_to_string(&filter_path).ok().as_deref() != Some(FILTER_LUA) {
        fs::write(&filter_path, FILTER_LUA)?;
        changed = true;
    }

    let rime_lua = user.join("rime.lua");
    let existing_lua = match fs::read_to_string(&rime_lua) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if let Some(updated) = patch_rime_lua(existing_lua.as_deref()) {
        fs::write(&rime_lua, updated)?;
        changed = true;
    }

    for schema_id in schemas {
        let custom_path = user.join(format!("{schema_id}.custom.yaml"));
        let existing = match fs::read_to_string(&custom_path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        if let Some(updated) = patch_custom_yaml(existing.as_deref()) {
            fs::write(&custom_path, updated)?;
            changed = true;
        }
    }

    Ok(changed)
}

fn discover_bopomofo_schemas(shared: &Path, user: &Path) -> io::Result<BTreeSet<String>> {
    let mut contents = Vec::new();
    for dir in [shared, user] {
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(id) = name.strip_suffix(".schema.yaml") else {
                continue;
            };
            if matches!(id, "allbpm" | "symbols_bpmf") {
                continue;
            }
            if !entry.file_type()?.is_file() {
                continue;
            }
            if let Ok(text) = fs::read_to_string(entry.path()) {
                contents.push((id.to_owned(), text));
            }
        }
    }

    let mut matched = BTreeSet::new();
    for (id, text) in &contents {
        if text.contains(DAQIAN_ALPHABET) {
            matched.insert(id.clone());
        }
    }
    loop {
        let before = matched.len();
        for (id, text) in &contents {
            if matched.contains(id) {
                continue;
            }
            if references_included_schema(text, &matched) {
                matched.insert(id.clone());
            }
        }
        if matched.len() == before {
            break;
        }
    }
    Ok(matched)
}

fn references_included_schema(text: &str, matched: &BTreeSet<String>) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("__include:") else {
            return false;
        };
        let target = rest.trim().trim_matches(|c| c == '"' || c == '\'');
        matched.iter().any(|id| {
            target
                .strip_prefix(id.as_str())
                .is_some_and(|suffix| suffix.starts_with(".schema:"))
        })
    })
}

fn patch_rime_lua(existing: Option<&str>) -> Option<String> {
    let block = format!(
        "{RIME_LUA_START}\n{FILTER_EXPORT} = require(\"filter_weasel_zhuyin_direct\")\n{RIME_LUA_END}\n"
    );
    match existing {
        None => Some(block),
        Some(text) => {
            if text.contains(FILTER_EXPORT) {
                return None;
            }
            let mut out = text.to_owned();
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&block);
            Some(out)
        }
    }
}

fn patch_custom_yaml(existing: Option<&str>) -> Option<String> {
    let Some(text) = existing else {
        return Some(format!("patch:\n  {FILTER_PATCH_KEY}: {FILTER_COMPONENT}\n"));
    };
    if text.contains(FILTER_COMPONENT) {
        return None;
    }
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let clean = text.trim_start_matches('\u{feff}');
    if clean
        .lines()
        .all(|line| line.trim().is_empty() || line.trim_start().starts_with('#'))
    {
        let mut out = text.to_owned();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(&format!(
            "patch:{eol}  {FILTER_PATCH_KEY}: {FILTER_COMPONENT}{eol}"
        ));
        return Some(out);
    }

    let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let patch_index = lines.iter().position(|line| {
        let stripped = line.trim_start_matches('\u{feff}');
        !stripped.starts_with([' ', '\t'])
            && stripped
                .strip_prefix("patch:")
                .is_some_and(|rest| {
                    let rest = rest.trim();
                    rest.is_empty() || rest.starts_with('#')
                })
    });

    let Some(patch_line) = patch_index else {
        let mut out = text.to_owned();
        if !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(&format!(
            "patch:{eol}  {FILTER_PATCH_KEY}: {FILTER_COMPONENT}{eol}"
        ));
        return Some(out);
    };

    // Walk the indented block owned by `patch:` to find its indentation and insertion end.
    let mut insert_at = patch_line + 1;
    let mut indent = "  ".to_owned();
    let mut is_sequence = false;
    let mut saw_child = false;
    for (idx, line) in lines.iter().enumerate().skip(patch_line + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            break;
        }
        if !saw_child {
            let leading_len = line.len() - line.trim_start().len();
            indent = line[..leading_len].to_owned();
            is_sequence = trimmed.starts_with("- ");
            saw_child = true;
        }
        insert_at = idx + 1;
    }

    let entry = if is_sequence {
        format!("{indent}- {FILTER_PATCH_KEY}: {FILTER_COMPONENT}")
    } else {
        format!("{indent}{FILTER_PATCH_KEY}: {FILTER_COMPONENT}")
    };

    let mut result_lines: Vec<String> = lines.iter().map(|&s| s.to_owned()).collect();
    // Avoid trailing empty element creating an extra blank line when original ended with newline.
    let ended_with_newline = text.ends_with('\n');
    if ended_with_newline && result_lines.last().is_some_and(String::is_empty) {
        result_lines.pop();
        if insert_at > result_lines.len() {
            insert_at = result_lines.len();
        }
    }
    result_lines.insert(insert_at, entry);
    let mut out = result_lines.join(eol);
    out.push_str(eol);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_empty_mapping_sequence_and_is_idempotent() {
        let fresh = patch_custom_yaml(None).unwrap();
        assert!(fresh.contains("patch:"));
        assert!(fresh.contains(FILTER_COMPONENT));
        assert_eq!(patch_custom_yaml(Some(&fresh)), None);

        let existing = "\
# Taiwan grammar\r\n\
patch:\r\n\
  grammar:\r\n\
    language: weasel-tw\r\n\
  translator/max_homophones: 7\r\n";
        let patched = patch_custom_yaml(Some(existing)).unwrap();
        assert!(patched.contains("language: weasel-tw"));
        assert!(patched.contains(&format!("  {FILTER_PATCH_KEY}: {FILTER_COMPONENT}\r\n")));
        assert_eq!(patch_custom_yaml(Some(&patched)), None);

        let with_trailing = "patch:\n  foo: 1\nother:\n  bar: 2\n";
        let patched = patch_custom_yaml(Some(with_trailing)).unwrap();
        let filter_pos = patched.find(FILTER_COMPONENT).unwrap();
        let other_pos = patched.find("other:").unwrap();
        assert!(filter_pos < other_pos);
        assert_eq!(patch_custom_yaml(Some(&patched)), None);

        let sequence = "patch:\n  - a: 1\n";
        let patched = patch_custom_yaml(Some(sequence)).unwrap();
        assert!(patched.contains(&format!("  - {FILTER_PATCH_KEY}: {FILTER_COMPONENT}\n")));
        assert_eq!(patch_custom_yaml(Some(&patched)), None);
    }

    #[test]
    fn rime_lua_patch_preserves_existing_code_and_is_idempotent() {
        let fresh = patch_rime_lua(None).unwrap();
        assert!(fresh.contains(FILTER_EXPORT));
        assert_eq!(patch_rime_lua(Some(&fresh)), None);

        let existing = "existing_filter = require(\"foo\")";
        let patched = patch_rime_lua(Some(existing)).unwrap();
        assert!(patched.starts_with("existing_filter = require(\"foo\")\n\n"));
        assert!(patched.contains(FILTER_EXPORT));
        assert_eq!(patch_rime_lua(Some(&patched)), None);
    }

    #[test]
    fn discovers_daqian_schemas_and_includes_but_skips_non_bopomofo() {
        let root = std::env::temp_dir().join(format!("weasel-zhuyin-disc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let shared = root.join("shared");
        let user = root.join("user");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(&user).unwrap();

        fs::write(
            shared.join("bopomofo.schema.yaml"),
            format!("speller:\n  alphabet: '{DAQIAN_ALPHABET} 6347'\n"),
        )
        .unwrap();
        fs::write(
            shared.join("bopomofo_tw.schema.yaml"),
            "__include: bopomofo.schema:/\n",
        )
        .unwrap();
        fs::write(
            user.join("bo_mixin2.schema.yaml"),
            format!("speller:\n  alphabet: \"{DAQIAN_ALPHABET} 3467\"\n"),
        )
        .unwrap();
        fs::write(
            user.join("allbpm.schema.yaml"),
            format!("speller:\n  alphabet: \"{DAQIAN_ALPHABET}\"\n"),
        )
        .unwrap();
        fs::write(
            shared.join("luna_pinyin.schema.yaml"),
            "speller:\n  alphabet: zyxwvutsrqponmlkjihgfedcba\n",
        )
        .unwrap();

        assert!(ensure_installed(&shared, &user).unwrap());
        assert!(!ensure_installed(&shared, &user).unwrap());
        assert!(user.join("lua").join(FILTER_FILE).is_file());
        assert!(user.join("rime.lua").is_file());
        assert!(user.join("bopomofo.custom.yaml").is_file());
        assert!(user.join("bopomofo_tw.custom.yaml").is_file());
        assert!(user.join("bo_mixin2.custom.yaml").is_file());
        assert!(!user.join("allbpm.custom.yaml").exists());
        assert!(!user.join("luna_pinyin.custom.yaml").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn skips_non_bopomofo_roots_without_creating_files() {
        let root = std::env::temp_dir().join(format!("weasel-zhuyin-skip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let shared = root.join("shared");
        let user = root.join("user");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(&user).unwrap();
        fs::write(
            shared.join("rust_probe.schema.yaml"),
            "speller:\n  alphabet: '18'\n",
        )
        .unwrap();

        assert!(!ensure_installed(&shared, &user).unwrap());
        assert!(!user.join("lua").exists());
        assert!(!user.join("rime.lua").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "requires the pinned x64 DLL, set WEASEL_TEST_RIME_DLL"]
    fn live_librime_surfaces_direct_bopomofo_candidates_on_page_one_and_commits_cleanly() {
        use weasel_rime_engine::{DataMode, Engine, KeyEvent};

        let dll = std::path::PathBuf::from(
            std::env::var_os("WEASEL_TEST_RIME_DLL").expect("WEASEL_TEST_RIME_DLL"),
        );
        let root = std::env::temp_dir().join(format!("weasel-zhuyin-live-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let shared = root.join("shared");
        let user = root.join("user");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(&user).unwrap();

        fs::write(
            shared.join("default.yaml"),
            "config_version: '1.0'\nschema_list:\n  - schema: direct_bpmf\n",
        )
        .unwrap();
        fs::write(
            shared.join("direct_bpmf.dict.yaml"),
            "---\nname: direct_bpmf\nversion: '1.0'\nsort: by_weight\n...\n\
             的\t2k7\t10000\n\
             都\t2. \t9000\n\
             到\t2l4\t8000\n\
             但\t204\t7000\n\
             對\t2jo4\t6000\n\
             嗎\ta8 \t10000\n\
             沒\tao6\t9000\n\
             買\ta93\t8000\n\
             面\tau04\t7000\n\
             喔\ti \t10000\n\
             哦\ti6\t9000\n\
             噢\ti4\t8000\n\
             蚵\ti6\t7000\n\
             和\tc84\t10000\n\
             好\tcl3\t9000\n\
             會\tcjo4\t8000\n\
             還\tc96\t7000\n",
        )
        .unwrap();
        fs::write(
            shared.join("direct_bpmf.schema.yaml"),
            format!(
                "schema:\n  schema_id: direct_bpmf\n  name: Direct Bopomofo Test\n  version: '1.0'\n\
                 menu:\n  page_size: 8\n\
                 engine:\n  processors: [ascii_composer, speller, selector, navigator, express_editor]\n  \
                 segmentors: [ascii_segmentor, abc_segmentor, fallback_segmentor]\n  \
                 translators: [script_translator]\n  filters: [uniquifier]\n\
                 speller:\n  alphabet: '{DAQIAN_ALPHABET} 6347'\n  initials: '{DAQIAN_ALPHABET}'\n  \
                 finals: ' 6347'\n  use_space: true\n  algebra:\n    \
                 - 'abbrev|^([1qaz2wsxedcrfv5tgbyhnujm8ik,9ol.0p;/-]).+$|$1|'\n\
                 translator:\n  dictionary: direct_bpmf\n  enable_user_dict: false\n"
            ),
        )
        .unwrap();

        assert!(ensure_installed(&shared, &user).unwrap());
        let engine = unsafe { Engine::open(&dll, &shared, &user, DataMode::Deploy) }.unwrap();
        let mut session = engine.create_session().unwrap();
        assert!(session.select_schema(c"direct_bpmf"));

        // Single toneless keys: ㄉ, ㄇ, ㄛ must appear on page 1 at slot 4 (index 3) while slot 1 stays Chinese.
        for (keys, expected_zhuyin, expected_top) in [
            ("2", "ㄉ", "的"),
            ("a", "ㄇ", "嗎"),
            ("i", "ㄛ", "喔"),
            ("c", "ㄏ", "和"),
            ("cc", "ㄏㄏ", "和和"),
        ] {
            session.clear();
            for b in keys.bytes() {
                assert!(session.process_key(KeyEvent {
                    keysym: i32::from(b),
                    modifiers: 0,
                }));
            }
            let page = session.snapshot().unwrap().page.expect("candidate page");
            assert_eq!(page.candidates[0].text, expected_top);
            let idx = page
                .candidates
                .iter()
                .position(|c| c.text == expected_zhuyin)
                .unwrap_or_else(|| {
                    panic!(
                        "expected {expected_zhuyin} on page 1 for {keys:?}, got {:?}",
                        page.candidates
                    )
                });
            assert!(idx > 0 && idx <= 3, "index={idx} for {expected_zhuyin}");
            assert!(session.select_candidate(idx));
            assert_eq!(session.take_commit().unwrap().as_deref(), Some(expected_zhuyin));
        }

        // Complete syllable with tone (2k7 = 的) must NOT inject toneless Bopomofo.
        session.clear();
        for b in b"2k7" {
            assert!(session.process_key(KeyEvent {
                keysym: i32::from(*b),
                modifiers: 0,
            }));
        }
        let page = session.snapshot().unwrap().page.expect("page for 2k7");
        assert_eq!(page.candidates[0].text, "的");
        assert!(page.candidates.iter().all(|c| c.text != "ㄉㄜ"));

        let _ = fs::remove_dir_all(&root);
    }
}
