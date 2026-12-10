use super::*;

const TITLECASE_2_BYTE: &[u32] = &[0x01C5, 0x01C8, 0x01CB, 0x01F2];

const TITLECASE_3_BYTE: &[u32] = &[
    0x1F88, 0x1F89, 0x1F8A, 0x1F8B, 0x1F8C, 0x1F8D, 0x1F8E, 0x1F8F, 0x1F98, 0x1F99, 0x1F9A, 0x1F9B,
    0x1F9C, 0x1F9D, 0x1F9E, 0x1F9F, 0x1FA8, 0x1FA9, 0x1FAA, 0x1FAB, 0x1FAC, 0x1FAD, 0x1FAE, 0x1FAF,
    0x1FBC, 0x1FCC, 0x1FFC,
];

/// JSON keys whose string values are ids, enums, timestamps or references,
/// kept as they are. Every other string value is free text and mapped.
const KEEP_KEYS: &[&str] = &[
    "type",
    "subtype",
    "role",
    "uuid",
    "parentUuid",
    "logicalParentUuid",
    "leafUuid",
    "sessionId",
    "session_id",
    "timestamp",
    "version",
    "userType",
    "requestId",
    "id",
    "tool_use_id",
    "name",
    "model",
    "stop_reason",
    "stop_sequence",
    "signature",
    "gitBranch",
    "level",
    "service_tier",
    "starts_at",
    "message",
    "related",
    "status",
    "state",
    "origin",
    "kind",
    "since",
    "at",
    "retry_after",
    "pending_links",
    "cite",
    "target",
    "command_id",
    "media_type",
    "provider",
];

/// Frontmatter keys of store Markdown whose values are free text.
const FREE_YAML_KEYS: &[&str] = &[
    "title", "heading", "term", "said", "reason", "cwd", "project", "host", "summary", "goals",
    "text", "note", "question", "answer", "content",
];

/// Frontmatter keys whose list items are free text.
const FREE_YAML_LISTS: &[&str] = &["topics"];

/// The prompt lines that list store labels in sorted order, and their
/// separators: mapping reorders them, so they compare as sets.
const SORTED_LINES: &[(&str, &str)] = &[("Existing topics: ", ", "), ("Existing terms: ", "; ")];

/// A keyed substitution of letters and digits. ASCII letters map to ASCII
/// letters of the same case and digits to digits, by a permutation the key
/// fixes; non-ASCII alphabetic characters map to letters of the same UTF-8
/// width and, when the source has case, the same case. Everything else,
/// whitespace and punctuation included, is kept, so lengths in bytes and
/// characters, word and sentence boundaries and any span relation between
/// two texts survive.
#[derive(Clone, Debug)]
pub struct Key {
    lower: [u8; 26],
    digits: [u8; 10],
    seed: u64,
}

impl Key {
    pub fn new(key: &str) -> Self {
        // FNV-1a, then splitmix64 for the shuffles: stable across platforms.
        let mut seed: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in key.bytes() {
            seed ^= u64::from(byte);
            seed = seed.wrapping_mul(0x0100_0000_01b3);
        }
        let mut state = seed;
        let mut next = move || {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut other_state = state;
            other_state = (other_state ^ (other_state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            other_state = (other_state ^ (other_state >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            other_state ^ (other_state >> 31)
        };
        let mut lower = *b"abcdefghijklmnopqrstuvwxyz";
        let mut digits = *b"0123456789";
        for set in [&mut lower[..], &mut digits[..]] {
            for index in (1..set.len()).rev() {
                let inner_index = usize::try_from(next() % (index as u64 + 1)).unwrap_or(0);
                set.swap(index, inner_index);
            }
        }
        Self {
            lower,
            digits,
            seed,
        }
    }

    pub fn char(&self, ch: char) -> char {
        if ch.is_ascii_lowercase() {
            char::from(self.lower[usize::from(ch as u8 - b'a')])
        } else if ch.is_ascii_uppercase() {
            char::from(self.lower[usize::from(ch as u8 - b'A')].to_ascii_uppercase())
        } else if ch.is_ascii_digit() {
            char::from(self.digits[usize::from(ch as u8 - b'0')])
        } else if !ch.is_ascii() && ch.is_alphabetic() {
            let hour =
                (u64::from(u32::from(ch)) ^ self.seed).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
            let pick = |base: u32, span: u64| {
                char::from_u32(base + u32::try_from(hour % span).unwrap_or(0)).unwrap_or(ch)
            };
            let pick_from = |chars: &[u32]| {
                let span = u64::try_from(chars.len()).unwrap_or(1);
                let index = usize::try_from(hour % span).unwrap_or(0);
                char::from_u32(chars[index]).unwrap_or(ch)
            };
            let is_titlecase = !ch.is_uppercase()
                && !ch.is_lowercase()
                && ch.to_uppercase().next() != ch.to_lowercase().next();
            match ch.len_utf8() {
                2 if is_titlecase => pick_from(TITLECASE_2_BYTE),
                2 if ch.is_uppercase() => pick(0x0410, 32),
                2 if ch.is_lowercase() => pick(0x0430, 32),
                2 => pick(0x05D0, 27), // Hebrew letters have no case.
                3 if is_titlecase => pick_from(TITLECASE_3_BYTE),
                3 if ch.is_uppercase() => pick(0x1C90, 43), // Georgian Mtavruli.
                3 if ch.is_lowercase() => pick(0x10D0, 43), // Georgian Mkhedruli.
                3 => pick(0x4E00, 0x5000),                  // CJK ideographs have no case.
                4 if ch.is_uppercase() => pick(0x10400, 40), // Deseret capitals.
                4 if ch.is_lowercase() => pick(0x10428, 40), // Deseret small letters.
                4 => pick(0x20000, 0x5000),                 // CJK Extension B has no case.
                _ => ch,
            }
        } else {
            ch
        }
    }

    /// Map free text, keeping structure scribe and Claude Code read inside
    /// it: tag names (`<pasted_content`, `</system-reminder>`), the word
    /// after `#` or `/` when it is `scribe`, and a first line that is a
    /// `/scribe` command. `escaped` text is a JSON string body: each escape
    /// sequence is copied as it is.
    pub fn text(&self, text: &str, escaped: bool) -> String {
        let mut out = String::with_capacity(text.len());
        let trimmed = text.trim_start();
        let mut rest = text;
        if trimmed.starts_with("/scribe") {
            let lead = text.len() - trimmed.len();
            let end = if escaped {
                trimmed.find("\\n")
            } else {
                trimmed.find('\n')
            }
            .map_or(text.len(), |index| lead + index);
            out.push_str(&text[..end]);
            rest = &text[end..];
        }
        let mut chars = rest.char_indices().peekable();
        while let Some((index, inner_ch)) = chars.next() {
            if escaped && inner_ch == '\\' {
                out.push(inner_ch);
                if let Some((_, other_ch)) = chars.next() {
                    out.push(other_ch);
                    if other_ch == 'u' {
                        for _ in 0..4 {
                            if let Some((_, ch)) = chars.next() {
                                out.push(ch);
                            }
                        }
                    }
                }
                continue;
            }
            if inner_ch == '<' || inner_ch == '#' || inner_ch == '/' {
                out.push(inner_ch);
                let after = &rest[index + 1..];
                let kept = if inner_ch == '<' {
                    let name = after.strip_prefix('/').unwrap_or(after);
                    let len = name
                        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
                        .unwrap_or(name.len());
                    if name.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
                        after.len() - name.len() + len
                    } else {
                        0
                    }
                } else if after.starts_with("scribe")
                    && !after[6..].starts_with(|ch: char| ch.is_alphanumeric())
                {
                    6
                } else {
                    0
                };
                for _ in 0..after[..kept].chars().count() {
                    if let Some((_, ch)) = chars.next() {
                        out.push(ch);
                    }
                }
                continue;
            }
            out.push(self.char(inner_ch));
        }
        out
    }
}

/// A string value that is an id or a timestamp whatever its key.
fn looks_like_id(text: &str) -> bool {
    let uuid = text.len() == 36
        && text.char_indices().all(|(index, ch)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                ch == '-'
            } else {
                ch.is_ascii_hexdigit()
            }
        });
    let timestamp = text.len() >= 20
        && text.as_bytes()[4] == b'-'
        && text.as_bytes()[10] == b'T'
        && text[..4].bytes().all(|byte| byte.is_ascii_digit());
    uuid || timestamp
}

/// Redact one JSON document (or a JSONL line) without reparsing it: keys,
/// numbers, literals, whitespace and escapes stay byte for byte; a string
/// value is mapped unless its nearest key is in [`KEEP_KEYS`] or it looks
/// like an id or timestamp. Text that is not JSON is mapped whole.
pub fn redact_json(key: &Key, src: &str) -> String {
    enum Ctx {
        Object { key: String, want_key: bool },
        Array { key: String },
    }
    if serde_json::from_str::<Value>(src.trim()).is_err() {
        return key.text(src, false);
    }
    let mut out = String::with_capacity(src.len());
    let mut stack: Vec<Ctx> = Vec::new();
    let bytes = src.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        match byte {
            b'{' => {
                stack.push(Ctx::Object {
                    key: String::new(),
                    want_key: true,
                });
                out.push('{');
                index += 1;
            }
            b'[' => {
                let parent = match stack.last() {
                    Some(Ctx::Object { key, .. } | Ctx::Array { key }) => key.clone(),
                    None => String::new(),
                };
                stack.push(Ctx::Array { key: parent });
                out.push('[');
                index += 1;
            }
            b'}' | b']' => {
                stack.pop();
                out.push(char::from(byte));
                index += 1;
            }
            b',' => {
                if let Some(Ctx::Object { want_key, .. }) = stack.last_mut() {
                    *want_key = true;
                }
                out.push(',');
                index += 1;
            }
            b'"' => {
                let mut end = index + 1;
                while end < bytes.len() && bytes[end] != b'"' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                let body = &src[index + 1..end];
                let is_key = matches!(stack.last(), Some(Ctx::Object { want_key: true, .. }));
                out.push('"');
                if is_key {
                    if let Some(Ctx::Object { key, want_key }) = stack.last_mut() {
                        body.clone_into(key);
                        *want_key = false;
                    }
                    out.push_str(body);
                } else {
                    let owner = match stack.last() {
                        Some(Ctx::Object { key, .. } | Ctx::Array { key }) => key.as_str(),
                        None => "",
                    };
                    if KEEP_KEYS.contains(&owner) || looks_like_id(body) {
                        out.push_str(body);
                    } else if let Some(embedded) = redact_embedded(key, body) {
                        out.push_str(&embedded);
                    } else {
                        out.push_str(&key.text(body, true));
                    }
                }
                out.push('"');
                index = end + 1;
            }
            _ => {
                let len = src[index..].chars().next().map_or(1, char::len_utf8);
                out.push_str(&src[index..index + len]);
                index += len;
            }
        }
    }
    out
}

/// A string value holding a JSON object, optionally in a ```` ```json ````
/// fence: the CLI's `result` text when it printed no `structured_output`.
/// Its keys are kept and its values redacted like any document; the result
/// is escaped again as a JSON string body.
fn redact_embedded(key: &Key, body: &str) -> Option<String> {
    let decoded: String = serde_json::from_str(&format!("\"{body}\"")).ok()?;
    let trimmed = decoded.trim();
    let inner = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .and_then(|body| body.strip_suffix("```"))
        .unwrap_or(trimmed)
        .trim();
    if !inner.starts_with('{') || serde_json::from_str::<Value>(inner).is_err() {
        return None;
    }
    let at = decoded.find(inner)?;
    let rewritten = format!(
        "{}{}{}",
        &decoded[..at],
        redact_json(key, inner),
        &decoded[at + inner.len()..]
    );
    let encoded = serde_json::to_string(&rewritten).ok()?;
    Some(encoded[1..encoded.len() - 1].to_owned())
}

/// Redact a store Markdown file: in the frontmatter, the values of
/// [`FREE_YAML_KEYS`] (block scalars included) and the items of
/// [`FREE_YAML_LISTS`]; in the body, every line but `##` section headings,
/// keeping a `### <n>. ` segment prefix. YAML escapes in a quoted value are
/// copied as they are.
pub fn redact_markdown(key: &Key, src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut fences = 0;
    // (indent, key) of the enclosing frontmatter mapping keys.
    let mut keys: Vec<(usize, String)> = Vec::new();
    // A block scalar of a free key: lines indented past this are mapped.
    let mut block: Option<usize> = None;
    for line in src.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        let newline = &line[body.len()..];
        if body == "---" && fences < 2 {
            fences += 1;
            out.push_str(line);
            continue;
        }
        if fences == 1 {
            let indent = body.len() - body.trim_start().len();
            if let Some(at) = block {
                if indent > at || body.trim().is_empty() {
                    out.push_str(&key.text(body, false));
                    out.push_str(newline);
                    continue;
                }
                block = None;
            }
            let item = body.trim_start().strip_prefix("- ");
            let entry = item.unwrap_or(body.trim_start());
            // The column the entry's key sits at, past any `- `.
            let column = indent + if item.is_some() { 2 } else { 0 };
            let pair = entry.split_once(": ").or_else(|| {
                entry
                    .strip_suffix(':')
                    .map(|key| (key, ""))
                    .filter(|(key, _)| !key.contains(' '))
            });
            let simple_key = pair.filter(|(key, _)| {
                !key.is_empty()
                    && key
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            });
            match simple_key {
                Some((name, value)) => {
                    keys.retain(|(at, _)| *at < column);
                    keys.push((column, name.to_owned()));
                    let prefix_len = body.len() - value.len();
                    out.push_str(&body[..prefix_len]);
                    if FREE_YAML_KEYS.contains(&name) {
                        if matches!(value.trim(), "|" | "|-" | "|+" | ">" | ">-" | ">+") {
                            out.push_str(value);
                            block = Some(column);
                        } else {
                            out.push_str(&key.text(value, value.starts_with('"')));
                        }
                    } else {
                        out.push_str(value);
                    }
                }
                None if item.is_some() => {
                    keys.retain(|(at, _)| *at <= indent);
                    let owner = keys.last().map(|(_, key)| key.as_str()).unwrap_or_default();
                    let value = item.unwrap_or_default();
                    out.push_str(&body[..body.len() - value.len()]);
                    if FREE_YAML_LISTS.contains(&owner) {
                        out.push_str(&key.text(value, value.starts_with('"')));
                    } else {
                        out.push_str(value);
                    }
                }
                None => out.push_str(body),
            }
            out.push_str(newline);
            continue;
        }
        if fences == 0 {
            out.push_str(line);
            continue;
        }
        if body.starts_with("## ") {
            out.push_str(line);
        } else if let Some(rest) = body.strip_prefix("### ") {
            let number = rest
                .find(". ")
                .filter(|at| rest[..*at].bytes().all(|byte| byte.is_ascii_digit()))
                .map_or(0, |at| at + 2);
            out.push_str("### ");
            out.push_str(&rest[..number]);
            out.push_str(&key.text(&rest[number..], false));
            out.push_str(newline);
        } else {
            out.push_str(&key.text(body, false));
            out.push_str(newline);
        }
    }
    out
}

/// Redact one recording file by its kind. `.args` and TOML are kept.
fn redact_file(key: &Key, name: &str, src: &str) -> String {
    if name.ends_with(".md") {
        redact_markdown(key, src)
    } else if name.ends_with(".jsonl") {
        src.split_inclusive('\n')
            .map(|line| {
                let body = line.trim_end_matches('\n');
                format!("{}{}", redact_json(key, body), &line[body.len()..])
            })
            .collect()
    } else if name.ends_with(".json") || name.ends_with(".out") {
        redact_json(key, src)
    } else {
        src.to_owned()
    }
}

/// Redact `from` into `to` (which must not exist) with `key`, in one step:
///
/// 1. map the transcript, the seed store, the model outputs and the
///    project directory name; keep `.args`, `fixture.json`'s ids and
///    expectations, and the store's config;
/// 2. replay the redacted recording in [`Mode::Record`] and write the
///    prompts scribe sends for it as the new `call-NNN.in`;
/// 3. check every new prompt has the original's length and, at each
///    character, either the original character or its mapped one (the
///    prompt template stays, the data is mapped), and that the arguments
///    are unchanged;
/// 4. replay the result strictly and check `fixture.json`'s expectations.
///
/// Any check that fails removes nothing and returns why; `to` then holds
/// the partial output for inspection.
pub fn redact_recording(from: &Path, to: &Path, key: &Key) -> Result<(), String> {
    if to.exists() {
        return Err(format!("{} already exists", to.display()));
    }
    let source = from
        .canonicalize()
        .map_err(|error| format!("{}: {error}", from.display()))?;
    let parent = to
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = parent
        .canonicalize()
        .map_err(|error| format!("{}: {error}", parent.display()))?;
    let name = to
        .file_name()
        .ok_or_else(|| format!("{} has no final path component", to.display()))?;
    let destination = parent.join(name);
    if destination.starts_with(&source) {
        return Err(format!(
            "output {} must be outside source {}",
            destination.display(),
            source.display()
        ));
    }
    let meta = Meta::read(from)?;
    let calls = recorded_calls(from);
    copy_mapped(from, to, key, true)?;
    let fixture_file = to.join("fixture.json");
    let mut fixture: Value = serde_json::from_slice(
        &std::fs::read(from.join("fixture.json")).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    fixture["project"] = Value::String(key.text(&meta.project, false));
    std::fs::write(
        &fixture_file,
        serde_json::to_string_pretty(&fixture).map_err(|error| error.to_string())? + "\n",
    )
    .map_err(|error| error.to_string())?;

    let run = rebuild(to, Mode::Record);
    if let Some(failure) = &run.replay_failure {
        return Err(format!("redacted replay: {failure}"));
    }
    if run.calls != calls {
        return Err(format!(
            "the redacted rebuild made {} model calls; the recording holds {calls}: {}",
            run.calls,
            text(&run.output.stderr)
        ));
    }
    for count in 1..=calls {
        let name = call_name(count);
        let (args, prompt) = run.request(count);
        let original_args =
            std::fs::read(from.join(format!("{name}.args"))).map_err(|error| error.to_string())?;
        if args != original_args {
            return Err(format!("{name}: the arguments changed"));
        }
        let original = std::fs::read_to_string(from.join(format!("{name}.in")))
            .map_err(|error| format!("{name}.in: {error}"))?;
        let prompt = String::from_utf8(prompt).map_err(|error| error.to_string())?;
        check_mapped(key, &original, &prompt).map_err(|entry| format!("{name}.in: {entry}"))?;
        std::fs::write(to.join(format!("{name}.in")), prompt).map_err(|error| error.to_string())?;
    }
    let strict = rebuild(to, Mode::Strict);
    if let Some(failure) = &strict.replay_failure {
        return Err(format!(
            "strict replay of the redacted recording: {failure}"
        ));
    }
    let report = strict.report();
    for field in ["windows", "segments", "warnings"] {
        if report["passes"][0][field] != fixture["expect"][field] {
            return Err(format!(
                "the redacted rebuild's {field} is {}, expected {}",
                report["passes"][0][field], fixture["expect"][field]
            ));
        }
    }
    Ok(())
}

/// `prompt` is `original` with some characters mapped by `key`: line for
/// line, each character is the recorded one or its mapped one, except that
/// a [`SORTED_LINES`] line holds the mapped items in any order.
pub fn check_mapped(key: &Key, original: &str, prompt: &str) -> Result<(), String> {
    let other_items: Vec<&str> = original.split('\n').collect();
    let items: Vec<&str> = prompt.split('\n').collect();
    if other_items.len() != items.len() {
        return Err(format!(
            "the recorded prompt has {} lines, the redacted run sent {}",
            other_items.len(),
            items.len()
        ));
    }
    for (count, (other, part)) in other_items.iter().zip(&items).enumerate() {
        let line = count + 1;
        if let Some((prefix, sep)) = SORTED_LINES
            .iter()
            .find(|(prefix, _)| other.starts_with(prefix))
        {
            let mut want: Vec<String> = other[prefix.len()..]
                .split(sep)
                .map(|item| key.text(item, false))
                .collect();
            let mut got: Vec<String> = part
                .strip_prefix(prefix)
                .ok_or_else(|| format!("line {line}: expected {prefix:?}"))?
                .split(sep)
                .map(str::to_owned)
                .collect();
            want.sort();
            got.sort();
            if want != got {
                return Err(format!("line {line}: the listed labels differ"));
            }
            continue;
        }
        let mut oc = other.chars();
        let mut pc = part.chars();
        let mut at = 0usize;
        loop {
            match (oc.next(), pc.next()) {
                (None, None) => break,
                (Some(other_ch), Some(ch)) if ch == other_ch || ch == key.char(other_ch) => at += 1,
                (left, right) => {
                    return Err(format!(
                        "line {line}, character {at}: recorded {left:?}, redacted run sent {right:?}"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Copy the tree at `from` to `to` with every file redacted, skipping the
/// `.in` prompts at the top level (they are rewritten from a replay).
fn copy_mapped(from: &Path, to: &Path, key: &Key, top: bool) -> Result<(), String> {
    std::fs::create_dir(to).map_err(|error| format!("{}: {error}", to.display()))?;
    make_private(to);
    let mut items: Vec<_> = std::fs::read_dir(from)
        .map_err(|error| error.to_string())?
        .filter_map(Result::ok)
        .collect();
    items.sort_by_key(std::fs::DirEntry::file_name);
    for item in items {
        let name = item.file_name().to_string_lossy().into_owned();
        let target = to.join(&name);
        if item
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            copy_mapped(&item.path(), &target, key, false)?;
            continue;
        }
        if top && (name.ends_with(".in") || name == "fixture.json") {
            continue;
        }
        let src = std::fs::read_to_string(item.path())
            .map_err(|error| format!("{}: {error}", item.path().display()))?;
        std::fs::write(&target, redact_file(key, &name, &src))
            .map_err(|error| error.to_string())?;
        make_private(&target);
    }
    Ok(())
}
