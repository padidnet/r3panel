//! Terminal rendering for the pure TUI state.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Wrap};
use ratatui::Frame;

use super::model::{ActionChoice, FieldKind, FormState, Message, Modal, Screen, TuiRole, TuiState};
use crate::domains;

/// Render one complete frame.
pub fn render(frame: &mut Frame, state: &TuiState) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(2),
        ])
        .split(area);
    render_header(frame, chunks[0], state);
    render_tabs(frame, chunks[1], state);
    render_body(frame, chunks[2], state);
    render_footer(frame, chunks[3], state);
    if let Some(modal) = &state.modal {
        render_modal(frame, area, state, modal);
    }
}

fn render_header(frame: &mut Frame, area: Rect, state: &TuiState) {
    let version = if state.data.status.version.is_empty() {
        env!("CARGO_PKG_VERSION")
    } else {
        state.data.status.version.as_str()
    };
    let role = match state.role {
        TuiRole::Root => "role root".to_string(),
        TuiRole::User => format!(
            "role user:{}",
            state
                .active_user()
                .map(|user| user.username.as_str())
                .unwrap_or("?")
        ),
    };
    let line = Line::from(vec![
        Span::styled(
            format!(" r3panel {version} "),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            state.screen.title().to_string(),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(
            format!("[{role}]"),
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!("   schema v{}", state.data.status.schema_version)),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn render_tabs(frame: &mut Frame, area: Rect, state: &TuiState) {
    let mut spans = Vec::new();
    for (index, screen) in state.screens().iter().enumerate() {
        let style = if *screen == state.screen {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        spans.push(Span::styled(
            format!(" {}:{} ", index + 1, screen.title()),
            style,
        ));
        spans.push(Span::raw(" "));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_body(frame: &mut Frame, area: Rect, state: &TuiState) {
    if !state.screens().contains(&state.screen) {
        render_dashboard(frame, area, state);
        return;
    }
    match state.screen {
        Screen::Dashboard => render_dashboard(frame, area, state),
        Screen::Users => render_users(frame, area, state),
        Screen::Packages => render_packages(frame, area, state),
        Screen::Domains => render_domains(frame, area, state),
        Screen::Databases => render_databases(frame, area, state),
        Screen::Keys => render_keys(frame, area, state),
        Screen::Cron => render_cron(frame, area, state),
        Screen::Audit => render_audit(frame, area, state),
        Screen::Jobs => render_jobs(frame, area, state),
    }
}

fn render_dashboard(frame: &mut Frame, area: Rect, state: &TuiState) {
    if state.role == TuiRole::User {
        render_user_dashboard(frame, area, state);
        return;
    }
    let status = &state.data.status;
    let line = |label: &str, value: String| {
        Line::from(vec![
            Span::styled(format!("{label:<16}"), Style::default().fg(Color::Yellow)),
            Span::raw(value),
        ])
    };
    let lines = vec![
        section("Panel"),
        line(
            "version",
            format!("{} (schema v{})", status.version, status.schema_version),
        ),
        line("state_dir", status.state_dir.clone()),
        line("user_root", status.user_root.clone()),
        line("run_dir", status.run_dir.clone()),
        line(
            "secrets key",
            if status.secrets_key_ready {
                "ready".to_string()
            } else {
                "missing".to_string()
            },
        ),
        Line::from(""),
        section("Hosting"),
        line(
            "users",
            format!(
                "{} total / {} running / {} stopped / {} suspended / {} error / {} disabled / {} root",
                status.users_total,
                status.users_running,
                status.users_stopped,
                status.users_suspended,
                status.users_error,
                status.users_disabled,
                status.users_root
            ),
        ),
        line("packages", status.packages.to_string()),
        line(
            "domains",
            format!(
                "{} total / {} verified / {} pending / {} failing",
                status.domains_total,
                status.domains_verified,
                status.domains_pending,
                status.domains_failing
            ),
        ),
        line(
            "databases",
            format!(
                "{} active / {} deleting / {} backups",
                status.databases_active, status.databases_deleting, status.database_backups
            ),
        ),
        line("ssh keys", status.ssh_keys.to_string()),
        line("cron jobs", status.cron_jobs.to_string()),
        Line::from(""),
        section("Work queue"),
        line("queue pending", format!("{:?}", status.queue_pending)),
        line("rename jobs", status.active_rename_jobs.to_string()),
        line(
            "bandwidth",
            format!(
                "period {} / {} bytes / {} limited",
                status.bandwidth_period,
                status.bandwidth_used_bytes,
                status.bandwidth_limited_users
            ),
        ),
        section("Updates"),
        line(
            "versions",
            format!(
                "current {} / latest {}",
                state.data.update.current_version,
                state.data.update.latest_version().unwrap_or("unknown")
            ),
        ),
        line(
            "check / job",
            format!(
                "check {} / job {}",
                state.data.update.check.status,
                match &state.data.update.latest_job {
                    Some(job) => format!(
                        "#{} v{} {} {}% stage {}",
                        job.id, job.target_version, job.status, job.percent, job.stage
                    ),
                    None => "none".to_string(),
                }
            ),
        ),
        line(
            "throttle user",
            format!(
                "limit={} tracked={} blocked={} failures={}",
                state.data.throttle.users_limit,
                state.data.throttle.users.tracked,
                state.data.throttle.users.blocked,
                state.data.throttle.users.failures
            ),
        ),
        line(
            "throttle ip",
            format!(
                "limit={} tracked={} blocked={} failures={}",
                state.data.throttle.ips_limit,
                state.data.throttle.ips.tracked,
                state.data.throttle.ips.blocked,
                state.data.throttle.ips.failures
            ),
        ),
    ];
    let paragraph = Paragraph::new(lines)
        .block(panel("Overview"))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

fn render_user_dashboard(frame: &mut Frame, area: Rect, state: &TuiState) {
    let Some(user) = state.active_user() else {
        let paragraph =
            Paragraph::new(Line::from("(no hosting user selected)")).block(panel("User overview"));
        frame.render_widget(paragraph, area);
        return;
    };
    let line = |label: &str, value: String| {
        Line::from(vec![
            Span::styled(format!("{label:<16}"), Style::default().fg(Color::Yellow)),
            Span::raw(value),
        ])
    };
    let mut lines = vec![
        section("Account"),
        line("id", user.id.to_string()),
        line("username", user.username.clone()),
        line(
            "display_name",
            if user.display_name.is_empty() {
                "-".to_string()
            } else {
                user.display_name.clone()
            },
        ),
        line(
            "email",
            if user.email.is_empty() {
                "-".to_string()
            } else {
                user.email.clone()
            },
        ),
        line("role", user.role.clone()),
        line("state", user.state.clone()),
        line(
            "disabled",
            if user.disabled { "yes" } else { "no" }.to_string(),
        ),
        line("php", user.php.clone()),
        line("package", state.data.package_name(user.package_id)),
        line("quota_mb", user.quota_mb.to_string()),
        line("quota_inodes", user.quota_inodes.to_string()),
        Line::from(""),
        section("Usage"),
    ];
    if let Some(view) = state.data.bandwidth_for(user.id) {
        lines.push(line(
            "bandwidth",
            format!(
                "{} / {} bytes / limit {} MiB / {}%",
                view.period,
                view.used_bytes,
                view.limit_mb,
                view.percent
                    .map(|percent| percent.to_string())
                    .unwrap_or_else(|| "unlimited".to_string())
            ),
        ));
    }
    if let Some(limits) = state.data.limits_for(user.id) {
        let effective = &limits.effective;
        lines.push(line(
            "limits",
            format!(
                "domains={} db={} keys={} cron={}",
                effective.max_domains,
                effective.max_databases,
                effective.max_ssh_keys,
                effective.max_cron_jobs
            ),
        ));
        lines.push(line(
            "resources",
            format!(
                "cpu={}% mem={}M io={} tasks={} rate={}KiB/s",
                effective.cpu_quota_percent,
                effective.memory_limit_mb,
                effective.io_weight,
                effective.max_processes,
                effective.bandwidth_rate_kbps
            ),
        ));
    }
    lines.push(line(
        "domains",
        state
            .data
            .domains
            .iter()
            .filter(|domain| domain.user_id == user.id)
            .count()
            .to_string(),
    ));
    lines.push(line(
        "databases",
        state
            .data
            .databases
            .iter()
            .filter(|row| row.database.user_id == user.id)
            .count()
            .to_string(),
    ));
    lines.push(line(
        "ssh keys",
        state
            .data
            .keys
            .iter()
            .filter(|row| row.key.user_id == user.id)
            .count()
            .to_string(),
    ));
    lines.push(line(
        "cron jobs",
        state
            .data
            .cron
            .iter()
            .filter(|row| row.job.user_id == user.id)
            .count()
            .to_string(),
    ));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Read-only user view. Press v to switch back to root.",
        Style::default().fg(Color::DarkGray),
    )));
    let paragraph = Paragraph::new(lines)
        .block(panel("User overview"))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

fn section(title: &str) -> Line<'static> {
    Line::from(Span::styled(
        title.to_string(),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
    ))
}

fn field(label: &str, value: impl Into<String>) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<14}"), Style::default().fg(Color::Yellow)),
        Span::raw(value.into()),
    ])
}

fn render_users(frame: &mut Frame, area: Rect, state: &TuiState) {
    let rows: Vec<Vec<String>> = state
        .data
        .users
        .iter()
        .map(|user| {
            vec![
                user.id.to_string(),
                user.username.clone(),
                user.role.clone(),
                user.state.clone(),
                if user.disabled { "yes" } else { "no" }.to_string(),
                state.data.package_name(user.package_id),
                format!("{} / {}", user.quota_mb, user.quota_inodes),
                user.php.clone(),
                state
                    .data
                    .bandwidth_for(user.id)
                    .map(bandwidth_label)
                    .unwrap_or_else(|| "-".to_string()),
            ]
        })
        .collect();
    let detail = state
        .data
        .users
        .get(state.selected())
        .map(|user| {
            vec![
                field("id", user.id.to_string()),
                field("username", user.username.clone()),
                field(
                    "display_name",
                    if user.display_name.is_empty() {
                        "-".to_string()
                    } else {
                        user.display_name.clone()
                    },
                ),
                field(
                    "email",
                    if user.email.is_empty() {
                        "-".to_string()
                    } else {
                        user.email.clone()
                    },
                ),
                field("role", user.role.clone()),
                field("state", user.state.clone()),
                field("disabled", if user.disabled { "yes" } else { "no" }),
                field("root", user.root.clone()),
                field("php", user.php.clone()),
                field("quota_mb", user.quota_mb.to_string()),
                field("quota_inodes", user.quota_inodes.to_string()),
                field("package", state.data.package_name(user.package_id)),
                field("unix user", crate::names::unix_user(&user.username)),
                field("created_at", user.created_at.to_string()),
            ]
            .into_iter()
            .chain(
                state
                    .data
                    .bandwidth_for(user.id)
                    .into_iter()
                    .flat_map(|view| {
                        vec![
                            field("bw period", view.period.clone()),
                            field("bw used_bytes", view.used_bytes.to_string()),
                            field("bw limit_mb", view.limit_mb.to_string()),
                            field(
                                "bw percent",
                                view.percent
                                    .map(|percent| format!("{percent}%"))
                                    .unwrap_or_else(|| "unlimited".to_string()),
                            ),
                            field("bw limited", if view.limited { "yes" } else { "no" }),
                            field("bw warned", if view.warned { "yes" } else { "no" }),
                        ]
                    }),
            )
            .chain(state.data.limits_for(user.id).into_iter().flat_map(|row| {
                let o = &row.overrides;
                let e = &row.effective;
                vec![
                    field(
                        "eff counts",
                        format!(
                            "domains={} db={} keys={} cron={}",
                            e.max_domains, e.max_databases, e.max_ssh_keys, e.max_cron_jobs
                        ),
                    ),
                    field(
                        "overrides",
                        format!(
                            "quota={:?} inodes={:?} bw={:?} php={:?}",
                            o.quota_mb, o.quota_inodes, o.bandwidth_mb, o.php
                        ),
                    ),
                    field(
                        "override counts",
                        format!(
                            "domains={:?} db={:?} keys={:?} cron={:?}",
                            o.max_domains, o.max_databases, o.max_ssh_keys, o.max_cron_jobs
                        ),
                    ),
                    field(
                        "resources",
                        format!(
                            "cpu={}% mem={}M io={} tasks={} rate={}KiB/s",
                            e.cpu_quota_percent,
                            e.memory_limit_mb,
                            e.io_weight,
                            e.max_processes,
                            e.bandwidth_rate_kbps
                        ),
                    ),
                ]
            }))
            .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    render_list(
        frame,
        area,
        "Users",
        &[
            "ID",
            "Username",
            "Role",
            "State",
            "Off",
            "Package",
            "Quota/Inodes",
            "PHP",
            "Bandwidth",
        ],
        &[
            Constraint::Length(6),
            Constraint::Length(14),
            Constraint::Length(5),
            Constraint::Length(9),
            Constraint::Length(4),
            Constraint::Length(10),
            Constraint::Length(14),
            Constraint::Length(4),
            Constraint::Length(12),
        ],
        rows,
        state.selected(),
        "User details",
        detail,
    );
}

fn bandwidth_label(view: &crate::system::UserBandwidthView) -> String {
    let used = view.used_bytes as f64 / (1024.0 * 1024.0);
    if view.unlimited {
        format!("{used:.1}/unlim")
    } else {
        format!("{used:.1}/{}", view.limit_mb)
    }
}

fn render_packages(frame: &mut Frame, area: Rect, state: &TuiState) {
    let rows: Vec<Vec<String>> = state
        .data
        .packages
        .iter()
        .map(|package| {
            vec![
                package.id.to_string(),
                package.name.clone(),
                package.quota_mb.to_string(),
                package.quota_inodes.to_string(),
                package.bandwidth_mb.to_string(),
                package.max_domains.to_string(),
                package.max_databases.to_string(),
                package.max_ssh_keys.to_string(),
                package.max_cron_jobs.to_string(),
                package.default_php.clone(),
            ]
        })
        .collect();
    let detail = state
        .data
        .packages
        .get(state.selected())
        .map(|package| {
            vec![
                field("id", package.id.to_string()),
                field("name", package.name.clone()),
                field("quota_mb", package.quota_mb.to_string()),
                field("quota_inodes", package.quota_inodes.to_string()),
                field("bandwidth_mb", package.bandwidth_mb.to_string()),
                field("cpu_quota_percent", package.cpu_quota_percent.to_string()),
                field("memory_limit_mb", package.memory_limit_mb.to_string()),
                field("io_weight", package.io_weight.to_string()),
                field("max_processes", package.max_processes.to_string()),
                field(
                    "bandwidth_rate_kbps",
                    package.bandwidth_rate_kbps.to_string(),
                ),
                field("max_domains", package.max_domains.to_string()),
                field("max_databases", package.max_databases.to_string()),
                field("max_ssh_keys", package.max_ssh_keys.to_string()),
                field("max_cron_jobs", package.max_cron_jobs.to_string()),
                field("default_php", package.default_php.clone()),
                field("created_at", package.created_at.to_string()),
                field("updated_at", package.updated_at.to_string()),
            ]
        })
        .unwrap_or_default();
    render_list(
        frame,
        area,
        "Packages",
        &[
            "ID", "Name", "QuotaMiB", "Inodes", "BandMB", "Dom", "DB", "Keys", "Cron", "PHP",
        ],
        &[
            Constraint::Length(4),
            Constraint::Length(12),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(7),
            Constraint::Length(5),
            Constraint::Length(5),
            Constraint::Length(5),
            Constraint::Length(5),
            Constraint::Length(5),
        ],
        rows,
        state.selected(),
        "Package details",
        detail,
    );
}

fn render_domains(frame: &mut Frame, area: Rect, state: &TuiState) {
    let domains: Vec<_> = state
        .data
        .domains
        .iter()
        .filter(|domain| state.shows_user(domain.user_id))
        .collect();
    let rows: Vec<Vec<String>> = domains
        .iter()
        .map(|domain| {
            vec![
                domain.host.clone(),
                state.data.username(domain.user_id),
                domain.web_path.clone(),
                domain.php.clone(),
                domain.status.clone(),
            ]
        })
        .collect();
    let detail = domains
        .get(state.selected())
        .map(|domain| {
            vec![
                field("host", domain.host.clone()),
                field("user", state.data.username(domain.user_id)),
                field("web_path", domain.web_path.clone()),
                field("php", domain.php.clone()),
                field("status", domain.status.clone()),
                field("verified_at", option_i64(domain.verified_at)),
                field("checked_at", option_i64(domain.checked_at)),
                field("failed_at", option_i64(domain.failed_at)),
                field("txt name", domains::verification_name(&domain.host)),
                field("txt value", format!("r3panel-verify={}", domain.token)),
            ]
        })
        .unwrap_or_default();
    render_list(
        frame,
        area,
        "Domains",
        &["Host", "User", "Web path", "PHP", "Status"],
        &[
            Constraint::Length(28),
            Constraint::Length(12),
            Constraint::Length(24),
            Constraint::Length(5),
            Constraint::Length(10),
        ],
        rows,
        state.selected(),
        "Domain details",
        detail,
    );
}

fn render_databases(frame: &mut Frame, area: Rect, state: &TuiState) {
    let databases: Vec<_> = state
        .data
        .databases
        .iter()
        .filter(|row| state.shows_user(row.database.user_id))
        .collect();
    let rows: Vec<Vec<String>> = databases
        .iter()
        .map(|row| {
            vec![
                row.username.clone(),
                row.database.name.clone(),
                row.database.state.clone(),
                if row.database.password_user {
                    "yes"
                } else {
                    "no"
                }
                .to_string(),
                row.database.password_version.to_string(),
                row.database.id.to_string(),
            ]
        })
        .collect();
    let detail = databases
        .get(state.selected())
        .map(|row| {
            let database = &row.database;
            let mut lines = vec![
                field("id", database.id.to_string()),
                field("user", row.username.clone()),
                field("name", database.name.clone()),
                field("state", database.state.clone()),
                field(
                    "password_user",
                    if database.password_user { "yes" } else { "no" },
                ),
                field("password_version", database.password_version.to_string()),
                field("rotated_at", option_i64(database.password_rotated_at)),
                field("created_at", database.created_at.to_string()),
            ];
            let backups: Vec<_> = state
                .data
                .backups
                .iter()
                .filter(|backup| backup.database_id == database.id)
                .collect();
            if backups.is_empty() {
                lines.push(field("backups", "-"));
            } else {
                for backup in backups {
                    lines.push(field(
                        &format!("backup {}", backup.backup.id),
                        format!(
                            "{} status={} size={}",
                            backup.backup.label, backup.backup.status, backup.backup.size_bytes
                        ),
                    ));
                }
            }
            lines
        })
        .unwrap_or_default();
    render_list(
        frame,
        area,
        "Databases",
        &["User", "Database", "State", "Pwd", "Ver", "ID"],
        &[
            Constraint::Length(12),
            Constraint::Length(28),
            Constraint::Length(10),
            Constraint::Length(4),
            Constraint::Length(4),
            Constraint::Length(6),
        ],
        rows,
        state.selected(),
        "Database details",
        detail,
    );
}

fn render_keys(frame: &mut Frame, area: Rect, state: &TuiState) {
    let keys: Vec<_> = state
        .data
        .keys
        .iter()
        .filter(|row| state.shows_user(row.key.user_id))
        .collect();
    let rows: Vec<Vec<String>> = keys
        .iter()
        .map(|row| {
            vec![
                row.username.clone(),
                row.key.id.to_string(),
                row.key.name.clone(),
                row.key.fingerprint.clone(),
            ]
        })
        .collect();
    let detail = keys
        .get(state.selected())
        .map(|row| {
            vec![
                field("id", row.key.id.to_string()),
                field("user", row.username.clone()),
                field("name", row.key.name.clone()),
                field("fingerprint", row.key.fingerprint.clone()),
                field("created_at", row.key.created_at.to_string()),
                field("public_key", row.key.public_key.clone()),
            ]
        })
        .unwrap_or_default();
    render_list(
        frame,
        area,
        "SSH keys",
        &["User", "ID", "Name", "Fingerprint"],
        &[
            Constraint::Length(12),
            Constraint::Length(5),
            Constraint::Length(16),
            Constraint::Min(20),
        ],
        rows,
        state.selected(),
        "Key details",
        detail,
    );
}

fn render_cron(frame: &mut Frame, area: Rect, state: &TuiState) {
    let cron: Vec<_> = state
        .data
        .cron
        .iter()
        .filter(|row| state.shows_user(row.job.user_id))
        .collect();
    let rows: Vec<Vec<String>> = cron
        .iter()
        .map(|row| {
            vec![
                row.username.clone(),
                row.job.id.to_string(),
                row.job.schedule.clone(),
                if row.job.enabled { "yes" } else { "no" }.to_string(),
                row.job.command.clone(),
            ]
        })
        .collect();
    let detail = cron
        .get(state.selected())
        .map(|row| {
            let job = &row.job;
            vec![
                field("id", job.id.to_string()),
                field("user", row.username.clone()),
                field("schedule", job.schedule.clone()),
                field("command", job.command.clone()),
                field("enabled", if job.enabled { "yes" } else { "no" }),
                field("timeout_s", job.timeout_seconds.to_string()),
                field("memory_mb", job.memory_mb.to_string()),
                field("log_file", format!("logs/cron/{}.log", job.id)),
                field("created_at", job.created_at.to_string()),
                field("updated_at", job.updated_at.to_string()),
            ]
        })
        .unwrap_or_default();
    render_list(
        frame,
        area,
        "Cron jobs",
        &["User", "ID", "Schedule", "On", "Command"],
        &[
            Constraint::Length(12),
            Constraint::Length(5),
            Constraint::Length(15),
            Constraint::Length(3),
            Constraint::Min(24),
        ],
        rows,
        state.selected(),
        "Cron details",
        detail,
    );
}

fn render_audit(frame: &mut Frame, area: Rect, state: &TuiState) {
    let rows: Vec<Vec<String>> = state
        .data
        .audit
        .iter()
        .map(|entry| {
            vec![
                entry.id.to_string(),
                entry.ts.to_string(),
                option_i64(entry.user_id),
                option_i64(entry.target_user_id),
                entry.action.clone(),
                entry.detail.clone(),
            ]
        })
        .collect();
    let detail = state
        .data
        .audit
        .get(state.selected())
        .map(|entry| {
            vec![
                field("id", entry.id.to_string()),
                field("ts", entry.ts.to_string()),
                field("actor", option_i64(entry.user_id)),
                field("target", option_i64(entry.target_user_id)),
                field("action", entry.action.clone()),
                field("detail", entry.detail.clone()),
            ]
        })
        .unwrap_or_default();
    let title = format!("Audit (limit {})", state.audit_limit);
    render_list(
        frame,
        area,
        &title,
        &["ID", "TS", "Actor", "Target", "Action", "Detail"],
        &[
            Constraint::Length(5),
            Constraint::Length(10),
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Length(20),
            Constraint::Min(16),
        ],
        rows,
        state.selected(),
        "Audit details",
        detail,
    );
}

fn render_jobs(frame: &mut Frame, area: Rect, state: &TuiState) {
    let jobs = state.data.rename_jobs();
    let rows: Vec<Vec<String>> = jobs
        .iter()
        .map(|job| {
            vec![
                job.id.to_string(),
                job.user_id.to_string(),
                job.old_username.clone(),
                job.new_username.clone(),
                job.status.clone(),
                job.stage.clone(),
            ]
        })
        .collect();
    let mut detail = vec![
        field(
            "queue_pending",
            format!("{:?}", state.data.jobs.queue_pending),
        ),
        Line::from(""),
    ];
    if let Some(job) = state.data.jobs.active_rename_jobs.get(state.selected()) {
        detail.extend([
            field("id", job.id.to_string()),
            field("user_id", job.user_id.to_string()),
            field("old_username", job.old_username.clone()),
            field("new_username", job.new_username.clone()),
            field("status", job.status.clone()),
            field("stage", job.stage.clone()),
            field("backup_dir", job.backup_dir.clone()),
            field("error", job.error.clone()),
        ]);
    } else {
        detail.push(Line::from("No active rename jobs."));
    }
    render_list(
        frame,
        area,
        "Rename jobs",
        &["ID", "User", "Old", "New", "Status", "Stage"],
        &[
            Constraint::Length(5),
            Constraint::Length(6),
            Constraint::Length(14),
            Constraint::Length(14),
            Constraint::Length(10),
            Constraint::Min(12),
        ],
        rows,
        state.selected(),
        "Jobs details",
        detail,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_list(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    headers: &[&str],
    widths: &[Constraint],
    rows: Vec<Vec<String>>,
    selected: usize,
    detail_title: &str,
    detail: Vec<Line<'static>>,
) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(67), Constraint::Percentage(33)])
        .split(area);
    let has_rows = !rows.is_empty();
    if has_rows {
        let table_rows: Vec<Row> = rows
            .into_iter()
            .map(|cells| Row::new(cells.into_iter().map(Cell::from).collect::<Vec<_>>()))
            .collect();
        let table = Table::new(table_rows, widths.to_vec())
            .header(
                Row::new(
                    headers
                        .iter()
                        .map(|header| Cell::from((*header).to_string()))
                        .collect::<Vec<_>>(),
                )
                .style(
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
            )
            .block(panel(title))
            .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED));
        let mut table_state = TableState::default();
        table_state.select(Some(selected));
        frame.render_stateful_widget(table, chunks[0], &mut table_state);
    } else {
        let empty = Paragraph::new(Line::from("(empty)"))
            .style(Style::default().fg(Color::DarkGray))
            .block(panel(title));
        frame.render_widget(empty, chunks[0]);
    }
    let detail_view = Paragraph::new(detail)
        .block(panel(detail_title))
        .wrap(Wrap { trim: false });
    frame.render_widget(detail_view, chunks[1]);
}

fn render_footer(frame: &mut Frame, area: Rect, state: &TuiState) {
    let hints = match (state.role, state.screen) {
        (TuiRole::User, _) => {
            "Tab/←→ screen  ↑↓ select  r refresh  v switch role  ? help  q quit  (read-only)"
        }
        (TuiRole::Root, Screen::Users) => {
            "Tab/←→ screen  ↑↓ select  a actions  r refresh  s start  x stop  p package  v user view  ? help  q quit"
        }
        (TuiRole::Root, _) => {
            "Tab/←→ screen  ↑↓ select  a actions  1-9 jump  r refresh  v user view  ? help  q quit"
        }
    };
    let mut lines = vec![Line::from(Span::styled(
        hints,
        Style::default().fg(Color::DarkGray),
    ))];
    if let Some(message) = &state.message {
        lines.push(message_line(message));
    } else {
        lines.push(Line::from(""));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn message_line(message: &Message) -> Line<'static> {
    if message.error {
        Line::from(Span::styled(
            message.text.clone(),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ))
    } else {
        Line::from(Span::styled(
            message.text.clone(),
            Style::default().fg(Color::Green),
        ))
    }
}

fn render_modal(frame: &mut Frame, area: Rect, state: &TuiState, modal: &Modal) {
    match modal {
        Modal::Help => render_help(frame, area),
        Modal::Confirm { prompt, .. } => render_confirm(frame, area, prompt),
        Modal::ActionMenu { choices, selected } => {
            render_action_menu(frame, area, choices, *selected)
        }
        Modal::Form(form) => render_form(frame, area, form),
        Modal::PackagePicker {
            username, selected, ..
        } => render_package_picker(frame, area, state, username, *selected),
    }
}

fn render_help(frame: &mut Frame, area: Rect) {
    let popup = centered(area, 72, 24);
    frame.render_widget(Clear, popup);
    let lines = vec![
        Line::from(Span::styled("Navigation", Style::default().fg(Color::Cyan))),
        Line::from("  Tab / Right / Left / BackTab  switch screens"),
        Line::from("  1-9                           jump to a screen"),
        Line::from("  Up / Down / j / k             select a row"),
        Line::from("  Home / End / g / G            first / last row"),
        Line::from("  r                             reload panel state"),
        Line::from("  v                             switch root / user role view"),
        Line::from("  a                             open action palette for this screen (root)"),
        Line::from("  ? / Esc / Enter               close this help"),
        Line::from("  q / Ctrl-C                    quit"),
        Line::from(""),
        Line::from(Span::styled("Actions", Style::default().fg(Color::Cyan))),
        Line::from("  a                             all actions for selected screen/row"),
        Line::from("  forms: type to edit, Tab/Up/Down move, Space toggles bool,"),
        Line::from("         Enter submits, Esc cancels; destructive actions confirm"),
        Line::from("  users: s start, x stop, p package picker (direct shortcuts)"),
        Line::from(""),
        Line::from("All mutations use the shared in-process service layer and are audited."),
    ];
    let paragraph = Paragraph::new(lines)
        .block(panel("Help"))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, popup);
}

fn render_confirm(frame: &mut Frame, area: Rect, prompt: &str) {
    let popup = centered(area, 64, 10);
    frame.render_widget(Clear, popup);
    let paragraph = Paragraph::new(prompt.to_string())
        .block(panel("Confirm"))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, popup);
}

fn render_action_menu(frame: &mut Frame, area: Rect, choices: &[ActionChoice], selected: usize) {
    let height = (choices.len() as u16 + 5).min(area.height);
    let popup = centered(area, 72, height);
    frame.render_widget(Clear, popup);
    let mut lines = vec![Line::from("Choose an action:"), Line::from("")];
    for (index, choice) in choices.iter().enumerate() {
        let marker = if index == selected { "> " } else { "  " };
        let style = if index == selected {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
        };
        lines.push(Line::from(Span::styled(
            format!("{marker}{}", choice.label),
            style,
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from("Up/Down select  Enter open  Esc cancel"));
    let paragraph = Paragraph::new(lines)
        .block(panel("Actions"))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, popup);
}

fn render_form(frame: &mut Frame, area: Rect, form: &FormState) {
    let height = (form.fields.len() as u16 + 7).min(area.height);
    let popup = centered(area, 84, height);
    frame.render_widget(Clear, popup);
    let mut lines = vec![
        Line::from(format!(
            "{} for {}",
            form.kind.title(),
            form.context
                .username
                .clone()
                .or_else(|| form.context.package_name.clone())
                .or_else(|| form.context.host.clone())
                .or_else(|| form.context.database_name.clone())
                .unwrap_or_else(|| "panel".to_string())
        )),
        Line::from(""),
    ];
    for (index, field) in form.fields.iter().enumerate() {
        let selected = index == form.selected;
        let value = if field.kind == FieldKind::Secret && !field.value.is_empty() {
            "*".repeat(field.value.chars().count())
        } else {
            field.value.clone()
        };
        let marker = if selected { "> " } else { "  " };
        let style = if selected {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
        };
        lines.push(Line::from(Span::styled(
            format!("{marker}{:<18} {}", format!("{}:", field.label), value),
            style,
        )));
    }
    lines.push(Line::from(""));
    if let Some(field) = form.selected_field() {
        lines.push(Line::from(format!("Hint: {}", field.hint)));
    }
    if let Some(error) = &form.error {
        lines.push(Line::from(Span::styled(
            format!("Error: {error}"),
            Style::default().fg(Color::Red),
        )));
    }
    lines.push(Line::from(
        "Up/Down/Tab field  Space toggles bool  Enter submit  Esc cancel",
    ));
    let paragraph = Paragraph::new(lines)
        .block(panel(form.kind.title()))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, popup);
}

fn render_package_picker(
    frame: &mut Frame,
    area: Rect,
    state: &TuiState,
    username: &str,
    selected: usize,
) {
    let height = (state.data.packages.len() as u16 + 6).min(area.height);
    let popup = centered(area, 64, height);
    frame.render_widget(Clear, popup);
    let mut lines = vec![
        Line::from(format!("Assign package for {username}:")),
        Line::from(""),
    ];
    let entries = std::iter::once("none (clear package)".to_string()).chain(
        state
            .data
            .packages
            .iter()
            .map(|package| format!("{} (id {})", package.name, package.id)),
    );
    for (index, label) in entries.enumerate() {
        let marker = if index == selected { "> " } else { "  " };
        let style = if index == selected {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
        };
        lines.push(Line::from(Span::styled(format!("{marker}{label}"), style)));
    }
    lines.push(Line::from(""));
    lines.push(Line::from("Up/Down select  Enter apply  Esc cancel"));
    let paragraph = Paragraph::new(lines)
        .block(panel("Package"))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, popup);
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    let x = area.x + (area.width - width) / 2;
    let y = area.y + (area.height - height) / 2;
    Rect::new(x, y, width, height)
}

fn option_i64(value: Option<i64>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "-".to_string())
}

fn panel(title: &str) -> Block<'_> {
    Block::default()
        .borders(Borders::ALL)
        .title(format!(" {title} "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packages::Package;
    use crate::store;
    use crate::system::Status;
    use crate::tui::model::{ActionKind, Data, Effect, Modal, Screen, TuiState};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn sample_data() -> Data {
        Data {
            status: Status {
                version: "0.2.0".to_string(),
                schema_version: 19,
                state_dir: "/var/lib/r3panel".to_string(),
                user_root: "/home".to_string(),
                run_dir: "/run/r3panel".to_string(),
                users_total: 2,
                users_running: 1,
                users_stopped: 1,
                users_suspended: 0,
                packages: 1,
                domains_total: 1,
                domains_verified: 1,
                databases_active: 1,
                ssh_keys: 1,
                cron_jobs: 1,
                queue_pending: vec![30_000],
                active_rename_jobs: 1,
                secrets_key_ready: true,
                bandwidth_period: "2026-12".to_string(),
                bandwidth_used_bytes: 1_572_864,
                bandwidth_limited_users: 1,
                ..Status::default()
            },
            users: vec![
                store::User {
                    id: 30_000,
                    username: "alice".to_string(),
                    display_name: "Alice".to_string(),
                    email: String::new(),
                    role: "user".to_string(),
                    disabled: false,
                    root: "/home/alice".to_string(),
                    php: "8.2".to_string(),
                    state: "stopped".to_string(),
                    quota_mb: 1024,
                    quota_inodes: 5000,
                    deleted_at: None,
                    suspended_at: None,
                    suspended_reason: String::new(),
                    created_at: 10,
                    package_id: Some(7),
                },
                store::User {
                    id: 30_001,
                    username: "bob".to_string(),
                    display_name: String::new(),
                    email: String::new(),
                    role: "user".to_string(),
                    disabled: true,
                    root: "/home/bob".to_string(),
                    php: "8.3".to_string(),
                    state: "running".to_string(),
                    quota_mb: 0,
                    quota_inodes: 0,
                    deleted_at: None,
                    suspended_at: None,
                    suspended_reason: String::new(),
                    created_at: 11,
                    package_id: None,
                },
            ],
            packages: vec![Package {
                id: 7,
                name: "starter".to_string(),
                quota_mb: 1024,
                quota_inodes: 5000,
                bandwidth_mb: 20_000,
                cpu_quota_percent: 0,
                memory_limit_mb: 0,
                io_weight: 0,
                max_processes: 0,
                bandwidth_rate_kbps: 0,
                max_domains: 2,
                max_databases: 2,
                max_ssh_keys: 2,
                max_cron_jobs: 2,
                sftp_enabled: true,
                webdav_enabled: true,
                ssh_shell_enabled: false,
                php_enabled: true,
                php_mode: "shared".to_string(),
                max_apps: 0,
                cron_enabled: true,
                default_php: "8.2".to_string(),
                created_at: 12,
                updated_at: 13,
            }],
            domains: vec![store::Domain {
                host: "shop.example.com".to_string(),
                user_id: 30_000,
                web_path: "sites/shop".to_string(),
                php: "8.2".to_string(),
                target_kind: "php".to_string(),
                php_settings_json: "{}".to_string(),
                php_extensions_json: "[]".to_string(),
                spa_fallback: false,
                app_id: None,
                target_port: None,
                token: "a".repeat(64),
                status: "verified".to_string(),
                verified_at: Some(20),
                checked_at: Some(21),
                failed_at: None,
                tls_mode: "off".to_string(),
                tls_source: "acme".to_string(),
                tls_status: "disabled".to_string(),
                tls_expires_at: None,
                tls_checked_at: None,
                tls_error: String::new(),
            }],
            databases: vec![super::super::model::DatabaseRow {
                username: "alice".to_string(),
                database: store::UserDatabase {
                    id: 3,
                    user_id: 30_000,
                    name: "alice_shop".to_string(),
                    state: "active".to_string(),
                    created_at: 14,
                    password_user: true,
                    password_version: 1,
                    password_rotated_at: Some(15),
                },
            }],
            keys: vec![super::super::model::KeyRow {
                username: "alice".to_string(),
                key: store::UserKey {
                    id: 4,
                    user_id: 30_000,
                    name: "laptop".to_string(),
                    public_key: "ssh-ed25519 AAAA".to_string(),
                    fingerprint: "SHA256:abc".to_string(),
                    created_at: 16,
                },
            }],
            cron: vec![super::super::model::CronRow {
                username: "alice".to_string(),
                job: store::CronJob {
                    id: 5,
                    user_id: 30_000,
                    schedule: "*/5 * * * *".to_string(),
                    command: "php cron.php".to_string(),
                    enabled: true,
                    timeout_seconds: 60,
                    memory_mb: 128,
                    created_at: 17,
                    updated_at: 18,
                },
            }],
            audit: vec![store::AuditEntry {
                id: 6,
                ts: 19,
                user_id: Some(30_000),
                target_user_id: Some(30_000),
                action: "user.create".to_string(),
                detail: "alice".to_string(),
            }],
            bandwidth: vec![
                super::super::model::BandwidthRow {
                    user_id: 30_000,
                    view: crate::system::UserBandwidthView {
                        period: "2026-12".to_string(),
                        used_bytes: 512 * 1024,
                        limit_mb: 1,
                        limit_bytes: 1024 * 1024,
                        unlimited: false,
                        percent: Some(50),
                        limited: false,
                        warned: true,
                    },
                },
                super::super::model::BandwidthRow {
                    user_id: 30_001,
                    view: crate::system::UserBandwidthView {
                        period: "2026-12".to_string(),
                        used_bytes: 0,
                        limit_mb: 0,
                        limit_bytes: 0,
                        unlimited: true,
                        percent: None,
                        limited: false,
                        warned: false,
                    },
                },
            ],
            backups: vec![super::super::model::DatabaseBackupRow {
                username: "alice".to_string(),
                database_id: 3,
                backup: store::DatabaseBackup {
                    id: 9,
                    database_id: 3,
                    user_id: 30_000,
                    label: "nightly".to_string(),
                    size_bytes: 4096,
                    checksum_sha256: "a".repeat(64),
                    status: "verified".to_string(),
                    created_at: 20,
                    completed_at: Some(21),
                },
            }],
            php_versions: vec!["8.2".to_string(), "8.3".to_string()],
            limits: vec![super::super::model::LimitsRow {
                user_id: 30_000,
                overrides: crate::packages::UserOverrides {
                    quota_mb: Some(2048),
                    ..Default::default()
                },
                effective: crate::packages::EffectiveLimits {
                    quota_mb: 2048,
                    quota_inodes: 5000,
                    bandwidth_mb: 20_000,
                    cpu_quota_percent: 0,
                    memory_limit_mb: 0,
                    io_weight: 0,
                    max_processes: 0,
                    bandwidth_rate_kbps: 0,
                    max_domains: 2,
                    max_databases: 2,
                    max_ssh_keys: 2,
                    max_cron_jobs: 2,
                    php: "8.2".to_string(),
                    sftp_enabled: true,
                    webdav_enabled: true,
                    ssh_shell_enabled: false,
                    php_enabled: true,
                    php_mode: "shared".to_string(),
                    max_apps: 0,
                    cron_enabled: true,
                },
            }],
            throttle: crate::system::ThrottleSnapshot {
                window: 900,
                users: crate::accounts::ThrottleCounters {
                    tracked: 2,
                    blocked: 1,
                    failures: 3,
                },
                users_limit: 10,
                ips: crate::accounts::ThrottleCounters {
                    tracked: 1,
                    blocked: 0,
                    failures: 1,
                },
                ips_limit: 30,
            },
            latest_rename_jobs: vec![store::RenameJob {
                id: 9,
                user_id: 30_001,
                old_username: "bob".to_string(),
                new_username: "bob2".to_string(),
                status: "completed".to_string(),
                stage: "completed".to_string(),
                backup_dir: String::new(),
                error: String::new(),
                created_at: 20,
                updated_at: 21,
                completed_at: Some(21),
            }],
            jobs: crate::system::Jobs {
                queue_pending: vec![30_000],
                active_rename_jobs: vec![store::RenameJob {
                    id: 8,
                    user_id: 30_000,
                    old_username: "alice".to_string(),
                    new_username: "alice2".to_string(),
                    status: "pending".to_string(),
                    stage: "pending".to_string(),
                    backup_dir: String::new(),
                    error: String::new(),
                    created_at: 22,
                    updated_at: 22,
                    completed_at: None,
                }],
            },
            update: crate::system::UpdateStatus::default(),
        }
    }

    fn draw(state: &TuiState) -> String {
        let backend = TestBackend::new(140, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, state)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut output = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                output.push_str(buffer.cell((x, y)).unwrap().symbol());
            }
            output.push('\n');
        }
        output
    }

    #[test]
    fn dashboard_and_tabs_render_status_counts() {
        let state = TuiState::new(sample_data());
        let screen = draw(&state);
        assert!(screen.contains("r3panel 0.2.0"));
        assert!(screen.contains("schema v19"));
        assert!(screen.contains("1:Dashboard"));
        assert!(screen.contains("9:Jobs"));
        assert!(screen.contains("2 total / 1 running / 1 stopped"));
        assert!(screen.contains("2026-12"));
        assert!(screen.contains("queue pending"));
        assert!(screen.contains("[30000]"));
        assert!(screen.contains("throttle user"));
        assert!(screen.contains("limit=10 tracked=2 blocked=1 failures=3"));
    }

    #[test]
    fn users_table_and_detail_render_and_package_picker_modal() {
        let mut state = TuiState::new(sample_data());
        state.screen = Screen::Users;
        let screen = draw(&state);
        assert!(screen.contains("Users"));
        assert!(screen.contains("alice"));
        assert!(screen.contains("starter"));
        assert!(screen.contains("/home/alice"));
        assert!(screen.contains("0.5/1"));
        assert!(screen.contains("eff counts"));
        assert!(screen.contains("s start"));

        state.modal = Some(Modal::PackagePicker {
            user_id: 30_000,
            username: "alice".to_string(),
            selected: 1,
        });
        let screen = draw(&state);
        assert!(screen.contains("Assign package for alice"));
        assert!(screen.contains("none (clear package)"));
        assert!(screen.contains("starter (id 7)"));
    }

    #[test]
    fn every_screen_renders_its_rows_and_details() {
        let mut state = TuiState::new(sample_data());
        for (screen, expected) in [
            (Screen::Packages, "default_php"),
            (Screen::Domains, "shop.example.com"),
            (Screen::Databases, "alice_shop"),
            (Screen::Keys, "SHA256:abc"),
            (Screen::Cron, "php cron.php"),
            (Screen::Audit, "user.create"),
            (Screen::Audit, "Audit (limit 200)"),
            (Screen::Jobs, "alice2"),
            (Screen::Jobs, "bob2"),
        ] {
            state.screen = screen;
            let rendered = draw(&state);
            assert!(rendered.contains(expected), "{screen:?} missing {expected}");
        }
    }

    #[test]
    fn user_role_dashboard_renders_scoped_read_only_view() {
        let mut state = TuiState::new(sample_data());
        state.role = TuiRole::User;
        state.role_user_id = Some(30_000);
        let screen = draw(&state);
        assert!(screen.contains("role user:alice"));
        assert!(screen.contains("User overview"));
        assert!(screen.contains("Read-only user view"));
        assert!(screen.contains("1:Dashboard"));
        assert!(screen.contains("5:Cron"));
        assert!(!screen.contains("9:Jobs"));
    }

    #[test]
    fn help_and_confirm_modals_render() {
        let mut state = TuiState::new(sample_data());
        state.modal = Some(Modal::Help);
        let screen = draw(&state);
        assert!(screen.contains("Navigation"));
        assert!(screen.contains("Actions"));
        state.modal = Some(Modal::Confirm {
            prompt: "Start user alice?\n\n[y] confirm   [n] cancel".to_string(),
            effect: Box::new(Effect::StartUser {
                id: 30_000,
                username: "alice".to_string(),
            }),
        });
        let screen = draw(&state);
        assert!(screen.contains("Start user alice"));
        assert!(screen.contains("[y] confirm"));
        state.modal = Some(Modal::ActionMenu {
            choices: vec![ActionChoice {
                kind: ActionKind::AddUser,
                label: "Add user".to_string(),
                context: Default::default(),
            }],
            selected: 0,
        });
        let screen = draw(&state);
        assert!(screen.contains("Choose an action"));
        assert!(screen.contains("Add user"));
        let mut form = crate::tui::actions::build_form(
            ActionKind::AddUser,
            Default::default(),
            &sample_data(),
        );
        form.error = Some("username is required".to_string());
        state.modal = Some(Modal::Form(form));
        let screen = draw(&state);
        assert!(screen.contains("Username"));
        assert!(screen.contains("Password"));
        assert!(screen.contains("Error: username is required"));
    }

    #[test]
    fn empty_state_and_error_message_render() {
        let mut state = TuiState::new(Data::default());
        state.screen = Screen::Users;
        state.set_message(super::Message::error("load failed"));
        let screen = draw(&state);
        assert!(screen.contains("(empty)"));
        assert!(screen.contains("load failed"));
    }
}
