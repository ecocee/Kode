//! Cache inspection and pruning (`kode cache status`, `kode cache prune`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::args::Options;
use crate::incremental;

const DEFAULT_MAX_GB: u64 = 10;

pub fn run(opts: &Options) -> Result<u8, String> {
    let sub = opts.file().unwrap_or("status");
    match sub {
        "status" => status(opts),
        "prune" => prune(opts),
        other => Err(format!(
            "unknown `kode cache` subcommand `{other}`; expected `status` or `prune`"
        )),
    }
}

struct Entry {
    path: PathBuf,
    size: u64,
    mtime: SystemTime,
}

fn collect_entries(dir: &Path, out: &mut Vec<Entry>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_entries(&path, out);
        } else if meta.is_file() {
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            out.push(Entry {
                path,
                size: meta.len(),
                mtime,
            });
        }
    }
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GiB", b / GB)
    } else if b >= MB {
        format!("{:.2} MiB", b / MB)
    } else if b >= KB {
        format!("{:.1} KiB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn status(opts: &Options) -> Result<u8, String> {
    let Some(root) = incremental::cache_root() else {
        println!("cache: disabled");
        return Ok(0);
    };
    if !root.exists() {
        println!("cache root: {} (empty)", root.display());
        return Ok(0);
    }
    let mut entries = Vec::new();
    collect_entries(&root, &mut entries);
    let mut buckets: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    let mut total_bytes = 0u64;
    for e in &entries {
        total_bytes = total_bytes.saturating_add(e.size);
        let bucket = e
            .path
            .strip_prefix(&root)
            .ok()
            .and_then(|rel| rel.components().next())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_else(|| "other".to_string());
        let slot = buckets.entry(bucket).or_insert((0, 0));
        slot.0 += 1;
        slot.1 = slot.1.saturating_add(e.size);
    }

    if opts.json {
        println!(
            "{{\"root\":{:?},\"files\":{},\"bytes\":{}}}",
            root.display().to_string(),
            entries.len(),
            total_bytes
        );
        return Ok(0);
    }

    println!("cache root: {}", root.display());
    println!(
        "total: {} ({} files)",
        format_bytes(total_bytes),
        entries.len()
    );
    for (bucket, (count, size)) in buckets {
        println!("  {bucket:<10} {:>10} ({count} files)", format_bytes(size));
    }
    Ok(0)
}

fn max_gb_budget(opts: &Options) -> u64 {
    if let Some(gb) = opts.max_gb {
        return gb;
    }
    if let Ok(v) = std::env::var("KODE_CACHE_MAX_GB") {
        if let Ok(gb) = v.trim().parse::<u64>() {
            return gb;
        }
    }
    DEFAULT_MAX_GB
}

fn remove_empty_dirs(dir: &Path, root: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            remove_empty_dirs(&p, root);
        }
    }
    if dir != root {
        let _ = std::fs::remove_dir(dir);
    }
}

fn prune(opts: &Options) -> Result<u8, String> {
    let Some(root) = incremental::cache_root() else {
        println!("cache: disabled");
        return Ok(0);
    };
    if !root.exists() {
        println!("cache prune: 0 files removed (0 B)");
        return Ok(0);
    }
    let budget_gb = max_gb_budget(opts);
    let limit_bytes = budget_gb.saturating_mul(1024 * 1024 * 1024);

    let mut entries = Vec::new();
    collect_entries(&root, &mut entries);
    let total_bytes: u64 = entries.iter().map(|e| e.size).sum();

    if limit_bytes > 0 && total_bytes <= limit_bytes {
        println!(
            "cache prune: {} within {} GiB limit; nothing to remove",
            format_bytes(total_bytes),
            budget_gb
        );
        return Ok(0);
    }

    // Oldest-first so hot workspace entries stay intact.
    entries.sort_by_key(|e| e.mtime);

    let mut remaining = total_bytes;
    let mut removed_count = 0usize;
    let mut freed_bytes = 0u64;
    for e in entries {
        if limit_bytes > 0 && remaining <= limit_bytes {
            break;
        }
        if opts.dry_run || std::fs::remove_file(&e.path).is_ok() {
            removed_count += 1;
            freed_bytes = freed_bytes.saturating_add(e.size);
            remaining = remaining.saturating_sub(e.size);
        }
    }
    if !opts.dry_run {
        remove_empty_dirs(&root, &root);
    }

    let verb = if opts.dry_run {
        "would remove"
    } else {
        "removed"
    };
    println!(
        "cache prune: {verb} {removed_count} files ({}), {} remaining",
        format_bytes(freed_bytes),
        format_bytes(remaining)
    );
    Ok(0)
}

/// Throttled size-capped auto-pruning (runs at most once every 10 minutes)
/// so the incremental cache stays within `KODE_CACHE_MAX_GB` (default 10 GiB),
/// trimming oldest entries to 85% of the limit when exceeded.
pub(crate) fn maybe_auto_prune() {
    let Some(root) = incremental::cache_root() else {
        return;
    };
    if !root.exists() {
        return;
    }
    let budget_gb = std::env::var("KODE_CACHE_MAX_GB")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_MAX_GB);
    if budget_gb == 0 {
        return;
    }
    let marker = root.join(".last_prune");
    if let Ok(meta) = std::fs::metadata(&marker) {
        if let Ok(mtime) = meta.modified() {
            if mtime.elapsed().map(|d| d.as_secs() < 600).unwrap_or(false) {
                return;
            }
        }
    }
    let _ = std::fs::write(&marker, b"1");

    let limit_bytes = budget_gb.saturating_mul(1024 * 1024 * 1024);
    let target_bytes = (limit_bytes / 100).saturating_mul(85);
    let mut entries = Vec::new();
    collect_entries(&root, &mut entries);
    let total_bytes: u64 = entries.iter().map(|e| e.size).sum();
    if total_bytes <= limit_bytes {
        return;
    }
    entries.sort_by_key(|e| e.mtime);
    let mut remaining = total_bytes;
    for e in entries {
        if remaining <= target_bytes {
            break;
        }
        if e.path == marker {
            continue;
        }
        if std::fs::remove_file(&e.path).is_ok() {
            remaining = remaining.saturating_sub(e.size);
        }
    }
    remove_empty_dirs(&root, &root);
}
