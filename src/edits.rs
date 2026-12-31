//! Operations out of a file, for a client whose own script made them: the same
//! list it would send, and from then on the same edit.
//!
//! The file is read like every other one a client names, inside the roots and
//! through no link that leads out of them. It may not be what the client thinks
//! it is, so until it has proved to be a list of operations nothing that stands
//! in it is said: where it is wrong, and what belongs there.

use std::io::Read;
use std::path::Path;

use serde_json::{json, Value};

use crate::asked;
use crate::contract::{Code, Error, Keyframe, Op, Result};
use crate::paths::Root;

/// The largest file, in bytes. A film of an hour was made with less than a tenth of it.
pub const MOST: u64 = 4 << 20;

/// The operations in the file at `path`.
pub(crate) fn read(root: &Root, path: &str) -> Result<Vec<Op>> {
    let wrong = |why: String| Error::new(Code::InvalidRequest, format!("ops_file {path:?}: {why}. Nothing was committed"));
    let bytes = held(&root.existing(path, "json")?, MOST, "put the edits in several files").map_err(|why| wrong(why.to_string()))?;
    // Some editors put a mark in front of what they write.
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let all: Value = serde_json::from_slice(text).map_err(|e| wrong(format!("it is not JSON at line {}, column {}", e.line(), e.column())))?;
    let Value::Array(all) = all else { return Err(wrong("it has to hold what ops takes, a list: [{\"op\": name, ...fields}, ...]".into())) };
    all.into_iter().enumerate().map(|(i, op)| asked::op(op.clone()).map_err(|_| wrong(format!("ops[{i}]{}", misfit(op))))).collect()
}

/// What the file at `real` holds. It was judged by its path; what is opened is looked
/// at once more, since another program may put something else there in between. `instead` is
/// what to do when it is larger than `most` bytes.
pub(crate) fn held(real: &Path, most: u64, instead: &str) -> std::io::Result<Vec<u8>> {
    let other = |why: String| std::io::Error::other(why);
    let mut how = std::fs::OpenOptions::new();
    how.read(true);
    #[cfg(unix)]
    {
        // Neither through a link that is new nor waiting for the other end of a pipe.
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut how, libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        // FILE_FLAG_OPEN_REPARSE_POINT: a link itself and not where it leads.
        std::os::windows::fs::OpenOptionsExt::custom_flags(&mut how, 0x0020_0000);
    }
    let file = how.open(real)?;
    let about = file.metadata()?;
    if !about.is_file() {
        return Err(other("it is not a regular file".into()));
    }
    let large = || other(format!("it is larger than {} MB, the most that is read; {instead}", most >> 20));
    if about.len() > most {
        return Err(large());
    }
    // It may have grown since.
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(large());
    }
    Ok(bytes)
}

/// Which part of an operation does not fit and what belongs there, in words that
/// are all the engine's own.
fn misfit(op: Value) -> String {
    let known = |name: &Value| serde_json::from_value::<Op>(json!({ "op": name })).err().is_none_or(|e| !e.to_string().starts_with("unknown variant"));
    let Some(name) = op.get("op").filter(|n| n.is_string() && known(n)).cloned() else {
        return " is no operation: each is {\"op\": name, ...fields}, with a name that edit_apply lists".into();
    };
    let called = name.as_str().unwrap_or_default();
    let Ok(op) = asked::own_names(op) else {
        return format!(" ({called}): id and its own name for the clip or layer say two different things; give one of them");
    };
    let Ok(op) = asked::moments(op) else {
        return format!(" ({called}): a time in it that hangs on a moment is none; it is {{ \"moment\": name, \"offset\": seconds }}, and keys under one on have at in seconds from it");
    };
    let refused = |op: &Value| serde_json::from_value::<Op>(op.clone()).err().map(|e| e.to_string());
    let Some(said) = refused(&op) else { return format!(" ({called}) does not fit") };
    let keys = op.get("keys").and_then(Value::as_array).into_iter().flatten().enumerate();
    if let Some((j, e)) = keys.filter_map(|(j, k)| Some((j, serde_json::from_value::<Keyframe>(k.clone()).err()?))).next() {
        return format!(" ({called}), keys[{j}]: {}", own_words(&e.to_string()));
    }
    // A field that the operation has, refused by itself in the same words, is the one.
    let fields = op.as_object().into_iter().flatten().filter(|(k, _)| *k != "op");
    let field = fields.map(|(k, v)| (k, refused(&json!({ "op": name, k: v })))).find(|(_, alone)| alone.as_ref() == Some(&said) && !said.starts_with("unknown field") && !said.starts_with("missing field"));
    match field {
        Some((field, _)) => format!(" ({called}), {field}: {}", own_words(&said)),
        None => format!(" ({called}): {}", own_words(&said)),
    }
}

/// `said` of a value that does not fit, without the value: what belongs there.
fn own_words(said: &str) -> String {
    // The value comes first and may hold anything, so the last such words are the engine's.
    let expected = || said.rfind(", expected ").map(|at| &said[at + 2..]);
    if said.starts_with("missing field `") || said.starts_with("data did not match any variant of untagged enum ") || said.starts_with("a time is an integer or ") {
        return crate::mcp::plainly(said.into());
    }
    for (start, instead) in [("unknown field `", "a field that is not known here"), ("unknown variant `", "a word that is not known here"), ("invalid ", "something else than belongs there")] {
        if said.starts_with(start) {
            return expected().map_or(instead.into(), |e| format!("{instead}, {e}"));
        }
    }
    match said.rfind("\" is not ").filter(|_| said.starts_with('"')) {
        Some(at) => format!("it{}", &said[at + 1..]),
        None => "a value that does not fit".into(),
    }
}
