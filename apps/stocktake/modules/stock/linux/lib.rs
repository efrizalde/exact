use super::api::{Context, Count, Operations, TallyArgs};
use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

#[derive(Default)]
pub struct Provider;

type Counts = BTreeMap<String, u64>;

fn product(code: &str) -> bool {
    (1..=48).contains(&code.len())
        && code
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
}

fn load(path: &Path) -> io::Result<Counts> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Counts::new()),
        Err(e) => return Err(e),
    };
    let mut counts = Counts::new();
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid saved counts");
    for row in text.lines() {
        let (code, value) = row.split_once('\t').ok_or_else(invalid)?;
        let quantity = value.parse::<u64>().map_err(|_| invalid())?;
        if !product(code) || quantity == 0 || counts.insert(code.into(), quantity).is_some() {
            return Err(invalid());
        }
    }
    Ok(counts)
}

fn save(ctx: &Context, path: &Path, counts: &Counts) -> io::Result<()> {
    let next = path.with_extension("tmp");
    // The directory lock excludes other writers, including during crash recovery.
    match fs::remove_file(&next) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&next)?;
    let mut write = || {
        for (code, n) in counts {
            writeln!(file, "{code}\t{n}")?;
        }
        file.sync_all()?;
        if ctx.cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "count cancelled",
            ));
        }
        fs::rename(&next, path)
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(&next);
    }
    result
}

impl Operations for Provider {
    fn tally(&mut self, ctx: &Context, args: TallyArgs) -> Result<Count, String> {
        let TallyArgs { code, change } = args;
        let list = change == "list";
        if !list && (!product(&code) || !matches!(change.as_str(), "add" | "remove")) {
            return Err("invalid stock change or product code".into());
        }
        let dir = ctx.data_dir()?;
        update(ctx, dir, code, &change).map_err(|e| e.to_string())
    }
}

fn update(ctx: &Context, dir: &Path, code: String, change: &str) -> io::Result<Count> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let lock = File::open(dir)?;
    lock.lock()?;
    if ctx.cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "count cancelled",
        ));
    }

    let path = dir.join("stock-v1");
    let mut counts = load(&path)?;
    let before = counts.get(&code).copied().unwrap_or_default();
    let after = match change {
        "add" => before
            .checked_add(1)
            .ok_or_else(|| io::Error::other("count overflow"))?,
        "remove" => before.saturating_sub(1),
        _ => 0,
    };
    let changed = change != "list" && before != after;
    if changed {
        if after == 0 {
            counts.remove(&code);
        } else {
            counts.insert(code.clone(), after);
        }
    }
    let total = counts
        .values()
        .copied()
        .try_fold(0u64, u64::checked_add)
        .ok_or_else(|| io::Error::other("count overflow"))?;
    if changed {
        save(ctx, &path, &counts)?;
        lock.sync_all()?;
    }
    Ok(Count {
        code,
        quantity: after.to_string(),
        total: total.to_string(),
        summary: counts
            .iter()
            .map(|(key, n)| format!("{key}  ·  {n}"))
            .collect::<Vec<_>>()
            .join("\n"),
    })
}
