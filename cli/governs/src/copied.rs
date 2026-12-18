//! The two maps beside the record: `copied/*.toml`, a record per path copied
//! from exact2 with the oracle that judges it (LLP 1177 §3), and
//! `owners.toml`, the path-ownership map (LLP 1172.025 B5).

use std::path::Path;

use exact_piece_table::under;
use serde::Deserialize;
use serde_json::Value;

/// A malformed file, by its repository-relative path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Malformed {
    pub file: String,
    pub message: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Copy {
    pub path: String,
    pub from: String,
    pub oracle: String,
    pub check: String,
    pub gate: bool,
    #[serde(skip)]
    pub file: String,
}

impl Copy {
    /// Whether the copied path covers `path`, or lies inside it.
    pub fn touches(&self, path: &str) -> bool {
        let own = self.path.trim_end_matches('/');
        path == own
            || path.starts_with(&format!("{own}/"))
            || path.is_empty()
            || own.starts_with(&format!("{path}/"))
    }
}

#[derive(Deserialize)]
struct CopyFile {
    #[serde(default)]
    copy: Vec<Copy>,
}

/// The text of a file that exists, or `None` when it does not; a file that
/// exists and cannot be read, or is not UTF-8, is malformed.
fn read_text(root: &Path, file: &str, what: &str) -> Result<Option<String>, Malformed> {
    let failed = |message: String| Malformed {
        file: file.to_string(),
        message,
    };
    match std::fs::read(root.join(file)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(failed(format!("{what} cannot be read: {e}"))),
        Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|e| {
            failed(format!(
                "{what} is not UTF-8: byte {} is not valid",
                e.utf8_error().valid_up_to()
            ))
        }),
    }
}

/// Every copy record, in file order. No `copied/` is no records; a file
/// that cannot be read or does not parse is malformed.
pub fn read_copies(root: &Path) -> (Vec<Copy>, Vec<Malformed>) {
    let (mut copies, mut malformed) = (Vec::new(), Vec::new());
    let read = match std::fs::read_dir(root.join("copied")) {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (copies, malformed),
        Err(e) => {
            malformed.push(Malformed {
                file: "copied".into(),
                message: format!("the copy records cannot be listed: {e}"),
            });
            return (copies, malformed);
        }
    };
    let mut names = Vec::new();
    for entry in read {
        match entry {
            Ok(e) => names.push(e.file_name().to_string_lossy().into_owned()),
            Err(e) => malformed.push(Malformed {
                file: "copied".into(),
                message: format!("the copy records cannot be listed: {e}"),
            }),
        }
    }
    names.retain(|n| n.ends_with(".toml"));
    names.sort();
    for name in names {
        let file = format!("copied/{name}");
        let text = match read_text(root, &file, "a copy record") {
            Ok(Some(text)) => text,
            Ok(None) => continue,
            Err(m) => {
                malformed.push(m);
                continue;
            }
        };
        match toml::from_str::<CopyFile>(&text) {
            Ok(parsed) => copies.extend(parsed.copy.into_iter().map(|mut c| {
                c.file = file.clone();
                c
            })),
            Err(e) => malformed.push(Malformed {
                file,
                message: format!(
                    "a copy record is `[[copy]]` with path, from, oracle, check and gate: {}",
                    e.message()
                ),
            }),
        }
    }
    (copies, malformed)
}

/// The ownership map's answer for a path.
pub enum Owner {
    /// There is no `owners.toml`.
    Absent,
    /// The most specific entry whose `path` (or one of its `paths`) covers
    /// the path, as written; `None` when none does.
    Entry(Option<Value>),
    /// It exists, and cannot be read, is not UTF-8 or does not parse.
    Malformed(Malformed),
}

/// Reads the entry with the longest matching path prefix in `owners.toml`.
pub fn owner(root: &Path, path: &str) -> Owner {
    let text = match read_text(root, "owners.toml", "the ownership map") {
        Ok(Some(text)) => text,
        Ok(None) => return Owner::Absent,
        Err(m) => return Owner::Malformed(m),
    };
    let value: toml::Value = match toml::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            return Owner::Malformed(Malformed {
                file: "owners.toml".into(),
                message: format!("the ownership map does not parse: {}", e.message()),
            })
        }
    };
    Owner::Entry(owner_entry(&value, path).map(|t| serde_json::to_value(t).expect("TOML is JSON")))
}

fn owner_entry<'a>(map: &'a toml::Value, path: &str) -> Option<&'a toml::Table> {
    let mut best: Option<(usize, &toml::Table)> = None;
    let mut stack = vec![map];
    while let Some(v) = stack.pop() {
        match v {
            toml::Value::Table(t) => {
                let paths = t
                    .get("path")
                    .into_iter()
                    .chain(
                        t.get("paths")
                            .and_then(|p| p.as_array())
                            .into_iter()
                            .flatten(),
                    )
                    .filter_map(|p| p.as_str());
                for p in paths {
                    if under(path, p) && best.is_none_or(|(len, _)| p.len() > len) {
                        best = Some((p.len(), t));
                    }
                }
                stack.extend(t.values());
            }
            toml::Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
    best.map(|(_, t)| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("exact-governs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_longest_whole_path_prefix_owns_the_path() {
        let map = toml::Value::Table(toml::toml! {
            [[owner]]
            path = "cli"
            owner = "cli"
            [[owner]]
            path = "cli/governs"
            owner = "record"
        });
        let lookup = |path| owner_entry(&map, path).map(|row| row["owner"].as_str().unwrap());
        assert_eq!(lookup("cli/tables"), Some("cli"));
        assert_eq!(lookup("cli"), Some("cli"));
        assert_eq!(lookup("cli/governs/src"), Some("record"));
        assert_eq!(lookup("client"), None);
    }

    #[test]
    fn a_record_that_cannot_be_read_is_malformed_and_absence_is_not() {
        let dir = scratch("unreadable");
        assert!(read_copies(&dir).1.is_empty());
        assert!(matches!(owner(&dir, "x"), Owner::Absent));

        std::fs::create_dir_all(dir.join("copied/dir.toml")).unwrap();
        std::fs::write(
            dir.join("copied/bytes.toml"),
            b"[[copy]]\npath = \"\xff\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("owners.toml")).unwrap();
        let (copies, malformed) = read_copies(&dir);
        let files: Vec<&str> = malformed.iter().map(|m| m.file.as_str()).collect();
        assert!(copies.is_empty());
        assert_eq!(
            files,
            ["copied/bytes.toml", "copied/dir.toml"],
            "{malformed:?}"
        );
        assert!(malformed[0].message.contains("UTF-8"), "{malformed:?}");
        assert!(matches!(owner(&dir, "x"), Owner::Malformed(_)));

        std::fs::remove_dir_all(dir.join("copied")).unwrap();
        std::fs::write(dir.join("copied"), b"").unwrap();
        assert_eq!(read_copies(&dir).1.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_touches_its_path_what_is_under_it_and_what_holds_it() {
        let copy = Copy {
            path: "vendor/taffy".into(),
            from: String::new(),
            oracle: String::new(),
            check: String::new(),
            gate: true,
            file: String::new(),
        };
        assert!(copy.touches("vendor/taffy/src") && copy.touches("vendor") && copy.touches(""));
        assert!(!copy.touches("vendor/taffyx") && !copy.touches("kernel"));
    }
}
