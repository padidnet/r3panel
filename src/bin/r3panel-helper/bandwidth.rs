//! Incremental nginx log accounting and HTTP-only bandwidth gating.
//!
//! The privileged helper reads the JSON access log written by nginx, maps
//! hosted domains and `/files/<username>/` traffic to tenant ids, stores usage
//! per UTC month, and enforces the configured policy. The unprivileged panel
//! never reads root-owned nginx logs or writes the runtime marker.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;

use r3panel::bandwidth::{self as rules, Policy};
use r3panel::{config, names, packages, store};

use crate::safe_fs::Dir;

/// Bound one helper run so a large backlog is drained over several timer ticks.
const MAX_BYTES_PER_RUN: u64 = 32 * 1024 * 1024;

/// Parse new log lines, update usage, then evaluate warnings/limits for every user.
pub fn sync(config: &config::Config, store: &mut store::Store, now: i64) -> Result<(), String> {
    let policy = Policy::parse(&config.bandwidth_policy)
        .ok_or_else(|| format!("invalid bandwidth_policy `{}`", config.bandwidth_policy))?;
    let owners: HashMap<String, i64> = store
        .domains()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|domain| (domain.host, domain.user_id))
        .collect();
    let usernames: HashMap<String, i64> = store
        .users()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|user| (user.username, user.id))
        .collect();
    ingest_log(
        config,
        store,
        now,
        &owners,
        &usernames,
        policy != Policy::None,
    )?;
    evaluate(config, store, policy, now)?;
    if let Some(cutoff) = rules::retention_cutoff_period(now, config.bandwidth_retention_months) {
        store
            .prune_bandwidth_usage(&cutoff)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Keep one user's nginx marker in sync with stored state (used by boot/converge).
pub fn sync_marker_for_user(
    config: &config::Config,
    store: &store::Store,
    user: &store::User,
    now: i64,
) -> Result<(), String> {
    let policy = Policy::parse(&config.bandwidth_policy)
        .ok_or_else(|| format!("invalid bandwidth_policy `{}`", config.bandwidth_policy))?;
    let period = rules::current_period(now);
    let limited = policy == Policy::HttpLimit
        && store
            .bandwidth_record(user.id, &period)
            .map_err(|error| error.to_string())?
            .is_some_and(|record| {
                record
                    .limited_at
                    .is_some_and(|timestamp| rules::current_period(timestamp) == period)
            });
    if limited {
        write_marker(config, user)
    } else {
        remove_marker(config, &user.username)
    }
}

/// Remove the over-limit marker for a username, ignoring an absent run dir file.
pub fn remove_marker(config: &config::Config, username: &str) -> Result<(), String> {
    let run = Dir::open(&config.run_dir)?;
    run.remove_in_child(username, names::BANDWIDTH_LIMITED_FILE)
}

fn write_marker(config: &config::Config, user: &store::User) -> Result<(), String> {
    if !matches!(user.state.as_str(), "running" | "starting") {
        return remove_marker(config, &user.username);
    }
    let run = Dir::open(&config.run_dir)?;
    let dir = run.child(&user.username)?;
    dir.write(names::BANDWIDTH_LIMITED_FILE, b"", 0o644, None)
}

fn ingest_log(
    config: &config::Config,
    store: &mut store::Store,
    now: i64,
    owners: &HashMap<String, i64>,
    usernames: &HashMap<String, i64>,
    account: bool,
) -> Result<(), String> {
    let path = &config.nginx_bandwidth_log;
    let path_text = path
        .to_str()
        .ok_or_else(|| "nginx_bandwidth_log is not UTF-8".to_string())?;
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    if !metadata.file_type().is_file() {
        return Err(format!(
            "{} is not a regular bandwidth log file",
            path.display()
        ));
    }
    let dev = i64::try_from(metadata.dev())
        .map_err(|_| format!("{}: device id out of range", path.display()))?;
    let inode = i64::try_from(metadata.ino())
        .map_err(|_| format!("{}: inode out of range", path.display()))?;
    let size = metadata.len();
    let cursor = store
        .bandwidth_cursor()
        .map_err(|error| error.to_string())?;
    let start = match &cursor {
        Some(cursor)
            if cursor.path == path_text
                && cursor.dev == dev
                && cursor.inode == inode
                && size >= cursor.offset as u64 =>
        {
            cursor.offset as u64
        }
        _ => 0,
    };
    if start >= size {
        return Ok(());
    }
    let file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut reader = BufReader::new(file);
    reader
        .seek(SeekFrom::Start(start))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let mut usage: BTreeMap<(i64, String), u64> = BTreeMap::new();
    let mut consumed = 0u64;
    let mut line = Vec::new();
    while consumed < MAX_BYTES_PER_RUN {
        line.clear();
        let read = reader
            .read_until(b'\n', &mut line)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if read == 0 || !line.ends_with(b"\n") {
            break;
        }
        consumed = consumed.saturating_add(read as u64);
        if account {
            let text = String::from_utf8_lossy(&line[..line.len() - 1]);
            if let Some((user_id, period, bytes)) = rules::account_line(&text, owners, usernames) {
                let entry = usage.entry((user_id, period)).or_default();
                *entry = entry.saturating_add(bytes);
            }
        }
    }
    if consumed == 0 {
        return Ok(());
    }
    let entries: Vec<(i64, String, u64)> = usage
        .into_iter()
        .map(|((user_id, period), bytes)| (user_id, period, bytes))
        .collect();
    let offset = i64::try_from(start.saturating_add(consumed))
        .map_err(|_| format!("{}: offset out of range", path.display()))?;
    let new_cursor = store::BandwidthCursor {
        path: path_text.to_string(),
        dev,
        inode,
        offset,
    };
    store
        .apply_bandwidth_tally(&new_cursor, &entries, now)
        .map_err(|error| error.to_string())
}

fn evaluate(
    config: &config::Config,
    store: &mut store::Store,
    policy: Policy,
    now: i64,
) -> Result<(), String> {
    let period = rules::current_period(now);
    let warn_percent = config.bandwidth_warn_percent;
    let users: HashMap<i64, store::User> = store
        .users()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|user| (user.id, user))
        .collect();
    for record in store
        .bandwidth_records(&period)
        .map_err(|error| error.to_string())?
    {
        let Some(user) = users.get(&record.user_id) else {
            continue;
        };
        if user.state == "suspended" {
            remove_marker(config, &user.username)?;
            continue;
        }
        if matches!(user.state.as_str(), "deleted" | "deleting") {
            if record.limited_at.is_some() || record.warned_period.is_some() {
                store
                    .set_bandwidth_state(user.id, None, None)
                    .map_err(|error| error.to_string())?;
            }
            remove_marker(config, &user.username)?;
            continue;
        }
        let limit_mb = effective_bandwidth(store, user)?;
        let limit_bytes = rules::limit_bytes(limit_mb);
        let over = limit_mb > 0 && record.bytes >= limit_bytes;
        let should_limit = policy == Policy::HttpLimit && over;
        let stored_limited = record.limited_at;
        let mut limited_at =
            stored_limited.filter(|timestamp| rules::current_period(*timestamp) == period);
        let mut warned_period = record.warned_period.clone();
        let mut changed = limited_at != stored_limited;
        let summary = format!(
            "period {period} used {} bytes limit {} MiB",
            record.bytes, limit_mb
        );
        if should_limit && limited_at.is_none() {
            limited_at = Some(now);
            changed = true;
            audit(store, user.id, "bandwidth.limit", &summary, now)?;
            let _ = store.add_notification(
                user.id,
                "bandwidth",
                "warning",
                &format!("Monthly bandwidth limit exceeded: {summary}"),
                now,
            );
        } else if !should_limit && stored_limited.is_some() {
            limited_at = None;
            changed = true;
            audit(store, user.id, "bandwidth.cleared", &summary, now)?;
        }
        if warning_reached(
            policy,
            warn_percent,
            limit_bytes,
            record.bytes,
            warned_period.as_deref(),
            &period,
        ) {
            warned_period = Some(period.clone());
            changed = true;
            let percent = if limit_bytes > 0 {
                (u128::from(record.bytes) * 100 / u128::from(limit_bytes)) as u64
            } else {
                0
            };
            audit(
                store,
                user.id,
                "bandwidth.warning",
                &format!(
                    "period {period} used {} bytes ({percent}%) limit {} MiB",
                    record.bytes, limit_mb
                ),
                now,
            )?;
            let _ = store.add_notification(
                user.id,
                "bandwidth",
                "warning",
                &format!("Monthly bandwidth usage reached {percent}% ({limit_mb} MiB limit)."),
                now,
            );
        }
        if changed {
            store
                .set_bandwidth_state(user.id, limited_at, warned_period.as_deref())
                .map_err(|error| error.to_string())?;
        }
        if policy == Policy::HttpLimit && limited_at.is_some() {
            write_marker(config, user)?;
        } else {
            remove_marker(config, &user.username)?;
        }
    }
    Ok(())
}

fn warning_reached(
    policy: Policy,
    warn_percent: u32,
    limit_bytes: u64,
    bytes: u64,
    warned_period: Option<&str>,
    period: &str,
) -> bool {
    if policy == Policy::None
        || warn_percent == 0
        || limit_bytes == 0
        || warned_period == Some(period)
    {
        return false;
    }
    u128::from(bytes) * 100 >= u128::from(limit_bytes) * u128::from(warn_percent)
}

fn effective_bandwidth(store: &store::Store, user: &store::User) -> Result<u64, String> {
    let package = match user.package_id {
        Some(id) => store.package_by_id(id).map_err(|error| error.to_string())?,
        None => None,
    };
    let overrides = store
        .user_overrides(user.id)
        .map_err(|error| error.to_string())?;
    Ok(packages::resolve(
        user.quota_mb,
        user.quota_inodes,
        &user.php,
        package.as_ref(),
        &overrides,
    )
    .bandwidth_mb)
}

fn audit(
    store: &mut store::Store,
    user_id: i64,
    action: &str,
    detail: &str,
    now: i64,
) -> Result<(), String> {
    store
        .audit(None, Some(user_id), action, detail, now)
        .map_err(|error| error.to_string())
}
