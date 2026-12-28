# Audit guide

**Scope:** the `r3panel` binary, the `r3panel-helper` binary, the static
deployment assets embedded in `scripts/install.sh`, the static WebUI under
`web/`, and the local CLI update-job/helper/worker flow in `scripts/update.sh`.
**Last reviewed:** 2026-12-23.

This document exists so an auditor can verify the security claims without
re-deriving the threat model. It maps every invariant from
[docs/security.md](docs/security.md) to the code that enforces it and the test that
proves it, lists the attack classes to look for, and records findings.

Auditors are expected to add findings to the log at the bottom. An invariant
without a test is a finding, not a note.

## How to audit

1. Read [docs/security.md](docs/security.md): assets, adversaries, trust boundaries,
   routing-policy boundary, residual risks.
2. Read [docs/design.md](docs/design.md): tenancy, lifecycle, queue contract, config
   generation.
3. Walk the invariant table below in order. For each row, read the code, run the
   test, and try to break the invariant by hand.
4. Check the privileged surface row by row. Everything outside it must be
   reachable without root.
5. Record anything that contradicts an invariant in the findings log, with a
   reproduction.

## Invariants

| ID | Invariant | Enforced in | Test / evidence |
|---|---|---|---|
| I1 | Unknown host, user, state or session fails closed | `config.rs` `Config::parse`; `users.rs` `State::parse`; `r3panel-helper` `converge`; `scripts/install.sh` / `/etc/nginx/r3panel/site.conf` (421/503) | `config::tests::unknown_keys_fail_closed`, `users::tests::state_round_trip`; rehearsal: unknown host → 421 |
| I2 | No caller-supplied absolute path; roots derive from the id | `files.rs` `validate_relative`; `names.rs`; `store.rs` `add_user`; helper `derived_root` | `files::tests::rejects_traversal`; `names::tests`; `tampered_user_root_is_rejected_without_touching_it` |
| I3 | No helper shell; every helper process launch is fixed argv | `r3panel-helper` `Runner::exec`, `output`, `sql`; `cron::render_schedule_file` | grep for `sh -c`/`Command::new` in helper; the root cron include invokes a fixed `systemd-run` argv with validated/quoted fields, and only `/bin/sh` executes the root-owned user cron wrapper by design |
| I4 | The panel writes data, never logic | `r3panel.rs` (no nginx writes); `r3panel-helper` `sync_map`; the embedded nginx config in `scripts/install.sh` | grep `map::` outside helper is empty; `map::write` only called from the helper; `init_sets_safe_directory_modes`, `init_normalizes_existing_directory_modes`, `init_normalizes_database_mode`, `doctor_fix_creates_panel_paths_and_database_but_not_the_map`, `doctor_fix_repairs_directory_modes`, `doctor_fix_repairs_database_mode`, `doctor_fix_does_not_create_the_operator_user_root` |
| I5 | Installer validates every argument | `users.rs`; `domains.rs`; `r3panel-helper` `ensure_*`, `converge` | `users::tests`, `domains::tests` (wildcard, IDN, traversal), fuzz targets `domains`, `queue_name` |
| I6 | One database account per user, explicit privileges scoped to one database with no global `CREATE`; table DDL including `DROP` allowed, database creation/deletion blocked by Adminer wrapper and panel lifecycle | `plan.rs` `database_sql`; `scripts/adminer-wrapper.php` installed by `scripts/install.sh` | `plan::tests::sql_uses_the_user_account_and_custom_database_grants`; never `ON *.*`; helper/integration assert table DDL works and CREATE DATABASE is denied; integration asserts wrapper `403` for database create/delete |
| I7 | Usernames never become paths/units/databases | `names.rs` takes `i64`; no `User.username` use in generators | `names::tests`; grep for `username` in `names.rs`/`plan.rs` |
| I8 | Only root writes routing policy | `r3panel-helper` `sync_map`; root-owned map dir; `docs/deployment.md` | rehearsal: panel write → `Permission denied`; map `root:root 0644` |
| I9 | Routing targets derive from the id, never stored | `map.rs` `render_checked`; `plan.rs` | `map::tests::checked_render_rejects_tampered_rows`; helper test asserts derived root/socket |
| I10 | No plaintext secrets in panel state, logs, errors or list responses; opt-in database password secrets are sealed and password handoff is transient | `secrets.rs`; `store.rs` `database_secrets`; `api/user_handlers.rs`; `control.rs`; helper redaction; `os_password.rs` | `store::tests::database_password_secret_lifecycle_and_backup_metadata`, `api::tests::database_password_users_secrets_rotation_and_backup_metadata`, helper `password_database_user_is_converged_rotated_disabled_and_redacted`, `os_password_files_reconcile_once_via_chpasswd_and_redact` |
| I11 | Generated files validated before reload, last good kept | `r3panel-helper` `validate_and_reload_fpm`, `reload_nginx`; `map::write` rename | helper tests; rehearsal nginx `-t` |
| I15 | Panel verification status is advisory; routing uses the root proof | `store.rs` status column; helper `sync_map` | `failed_revalidation_keeps_routing_within_grace` asserts `failing`; `unverified_or_forged_domains_are_not_routed` |
| I14 | Wildcards are leftmost, base-verified, and exact keys win | `domains.rs` (`normalize`, `verification_name`); `map.rs` | `domains::tests::accepts_leftmost_wildcards`, `rejects_broad_or_misplaced_wildcards`, `verification_names_use_the_base_of_a_wildcard`; map wildcard test (`hostnames;`); rehearsal exact-over-wildcard |
| I13 | Only DNS-verified hosts are routed | `r3panel-helper` `verify_domains`, `sync_map`, `verified.rs`; root-only store; `txt.rs` exact matcher; 30-day revalidation with 24-hour grace | helper tests `dns_verification_routes_a_host`, `unverified_or_forged_domains_are_not_routed`, `stale_verification_is_refreshed`, `failed_revalidation_keeps_routing_within_grace`, `failed_revalidation_revokes_after_grace`; `txt::tests`; fuzz target `txt` |
| I12 | The queue carries ids, never commands | `queue.rs` `request_id`, `enqueue`, `pending`; helper reads desired state from SQLite | `queue::tests`, fuzz target `queue_name` |
| I16 | Panel state paths use fixed modes | `modes.rs` `normalize_directory`, `normalize_file`, `set_mode`; `r3panel.rs` `database_check`; `init` | `init_sets_safe_directory_modes`, `init_normalizes_existing_directory_modes`, `init_normalizes_database_mode`, `doctor_fix_repairs_directory_modes`, `doctor_fix_repairs_database_mode` |
| I17 | API sessions are hashed and bounded | `auth.rs` argon2id/token hash; `accounts.rs` sessions; `api.rs` cookie/CSRF | `auth::tests`, `accounts::tests::sessions_are_capped_and_expire`, `accounts::tests::password_change_can_keep_one_session`, `api::tests::login_sessions_and_csrf`, `api::tests::password_change_keeps_current_session_and_revokes_others`, `accounts::tests::login_throttle_is_persistent_and_expires`, `accounts::tests::ip_login_throttle_is_persistent_and_expires`, `api::tests::login_throttle_returns_429_and_is_cleared_by_success`, `api::tests::ip_login_throttle_is_enforced`, `api::tests::client_ip_groups_ipv6_by_64_and_unwraps_mapped_ipv4` |
| I18 | Non-root users see only assigned users | `api.rs` `authorize_user`; `accounts.rs` `can_access`, `user_ids` | `api::tests::user_provisioning_is_idempotent_and_scoped`, `api::tests::domains_follow_user_scope` |
| I19 | Only root manages panel users and assignments | `api/users.rs` `require_root`; `accounts.rs` `set_role`, `set_disabled`, `grant_user` | `api::tests::root_manages_users_and_assignments`, `accounts::tests::role_changes_respect_the_last_root` |
| I20 | Throttle counters are aggregate-only; JSON is root-only | `system.rs` shared snapshot/render; `api/metrics.rs` JSON auth/root check and public Prometheus gauges; `accounts.rs` aggregate queries | `api::tests::metrics_are_root_only_and_count_active_throttles`, `accounts::tests::throttle_metrics_count_only_active_keys`, `http::tests::writes_prometheus_content_type` |
| I21 | State changes are audited; helper actor is NULL | `accounts.rs` `audit`; API handlers; helper `audit` calls | helper tests `starting_user_is_provisioned_and_marked_running`, `deleting_moves_the_tree_and_marks_deleted`, `stopping_removes_the_pool_ready_and_crontab`, `purge_removes_expired_rows_and_trash`; API audit paths |
| I22 | SSH public keys are plain validated lines; tenant keys live only in the root-owned `AuthorizedKeysFile`, while global `.ssh` paths remain for operator/root logins | `keys.rs`; helper `write_authorized_keys`; `plan.rs` `sshd_config`; helper `sync_sshd` | `keys::tests`, `provision_syncs_keys_databases_and_crontab`, `authorized_keys_symlink_is_rejected`, `sshd_config_uses_root_keys_parent_chroot_and_user_start_dir` |
| I23 | SFTP is chrooted to root-owned parent with password + optional public-key auth, starts in user tree, no forwarding/TTY | `plan.rs` `sshd_config`; sshd include installed by `scripts/install.sh`; helper `ensure_user` unlock `*` | `sshd_config_uses_root_keys_parent_chroot_and_user_start_dir`; rehearsal `sftp` put/pwd in `/39999` |
| I24 | File authorization checks cookie or Basic panel credentials, throttle, and user assignment; credentials never reach Dufs | `api.rs` `attempt_password`/`authorize_request_user`; `api/files.rs`; `api/adminer.rs`; `nginx/r3panel-files.conf` | `api::tests::files_authorize_accepts_cookie_and_basic_with_user_scope`, `api::tests::basic_auth_shares_login_throttling`, nginx auth_request rehearsal |
| I25 | Dufs runs as user uid, public `files.sock` is root:`r3panel-web` `0660`, backend socket is in `0700` user dir; stopped keeps file access, delete removes it | helper `ensure_run_dir`, `provision`, `disable_files`, `delete`; systemd unit templates | helper tests `starting_user_is_provisioned_and_marked_running`, `stopped_user_keeps_file_services_and_authorized_keys`, `delete_stops_file_services_drops_databases_and_removes_keys`; unit syntax check |
| I26 | Package limits and overrides are validated; effective values are materialized; assigned packages cannot be deleted; CLI/API/TUI share enforcement | `packages.rs`; `control.rs`; `store.rs`; `api/package_handlers.rs`; `tui/mod.rs` | `packages::tests`; `store::tests::packages_and_user_overrides_roundtrip_with_delete_guard`; `api::tests::packages_limits_and_overrides_are_root_managed`; `tui::tests::load_and_effects_use_shared_service_layer` |
| I27 | Read-only system/audit/jobs endpoints are root-only and TUI mutations are audited through `control` | `system.rs`; `api/system_handlers.rs`; `tui/mod.rs`; `tui/model.rs` | `api::tests::system_status_audit_and_jobs_are_root_only`; `tui::model::tests`; `tui::ui::tests` |
| I28 | Bandwidth accounting reads root-owned nginx logs only in the helper; usage/limit state is per-user scoped, retention is bounded and the over-limit marker is separate from lifecycle state | `bandwidth.rs`; helper `bandwidth.rs`/`tally`; `store.rs` v15 tables; `config.rs` `bandwidth_retention_months`; `system.rs`; `api/bandwidth_handlers.rs`; `map.rs`/`locations.conf` marker check | `bandwidth::tests` (`retention_cutoff_keeps_requested_months`); `store::tests::bandwidth_usage_cursor_and_state_roundtrip`; helper `bandwidth_tally_accounts_logs_and_enforces_http_limit`, `bandwidth_notify_warns_without_gating_and_new_month_clears`, `bandwidth_tally_prunes_usage_older_than_retention`; `api::tests::bandwidth_usage_is_reported_and_self_scoped` |
| I29 | TUI action palette reaches every local operator API mutation; CLI/TUI parameters, required/type/enum/boolean rules, handler allowed fields and optional/nullable field acceptance match the generated local OpenAPI document; read operations/exclusions are explicit; CLI arity is strict; OpenAPI security metadata matches handler auth | `tui/actions.rs` action specs/forms; `tui/apply.rs` shared-control dispatch; `parity.rs` root audit; `bin/r3panel.rs`/`users.rs` arity checks; CLI `user role`/`cron update`/backup/cron flags; `api/routes.rs` metadata; `api/openapi.rs` | `parity::cli_and_tui_cover_local_api_mutation_parameters`, `parity::tui_action_forms_match_declared_spec_fields`, `parity::tui_forms_validate_types_enums_required_fields_and_booleans`, `parity::api_handler_allowed_fields_match_openapi_request_body_fields`, `parity::read_operations_and_exclusions_are_intentional_and_mapped`, `api::tests::api_mutation_unknown_and_required_field_probes_from_openapi`, `api::tests::api_documented_optional_fields_are_accepted_from_openapi`, `api::tests::openapi_is_valid_and_covers_every_route`, `cli_parity::cli_commands_accept_documented_flags_and_reject_unknown_options`, `behavioral_parity::api_cli_tui_golden_state_and_presenter_parity`, `tui::tests::apply_effect_executes_mutation_families`, `tui::model::tests::every_screen_palette_opens_and_each_action_is_reachable_by_key` |
| I30 | Deployment/config artifacts stay aligned with Rust defaults and helper parsers; upgrades stop units, preserve recognized config keys with backup, validate nginx include layout, reload nginx and converge via helper | `config.rs`; `scripts/install.sh`; `docs/deployment.md`; `map::render`; `bandwidth::parse_log_line`; OpenAPI schema version | `parity::config_template_parser_defaults_and_docs_match`, `parity::nginx_map_and_bandwidth_log_match_rust_generators`, `parity::schema_version_matches_openapi_version`, `parity::installer_upgrade_stops_units_preserves_config_and_validates_nginx` |
| I31 | API tokens are separate hashed credentials with explicit scopes, optional expiry, immediate revocation and session-only management; token auth enforces account authorization plus route/method scope, skips CSRF only for token calls, and gates Dufs/HTTP API/WebDAV through nginx `auth_request` (including `files:read`/`files:write`) without exposing token secrets | `tokens.rs`; `store.rs` v16 `api_tokens`; `control.rs` token create/list/revoke; `api.rs` `RouteAccess`/token auth; `api/token_handlers.rs`; `api/routes.rs`; `scripts/install.sh` `files.conf` `X-Original-Method`; `docs/deployment.md` | `tokens::tests`; `store::tests::api_tokens_store_hashes_scopes_expiry_and_cascade`, `v15_database_migrates_to_v16_with_api_tokens`; `api::tests::api_tokens_are_hashed_scoped_and_session_managed`, `api::tests::file_tokens_enforce_read_write_scopes_and_basic_auth`, `api::tests::openapi_is_valid_and_covers_every_route`; `cli_parity` token CLI; `scripts/integration.sh` token Bearer/Basic Dufs scope rehearsal |
| I32 | Observability metrics cover API requests/failures, helper queue/runs/failures, user states, domain statuses and monthly bandwidth; JSON is root-only and public Prometheus is aggregate/label-bounded with no secrets or raw paths | `metrics.rs`; `system.rs` (`operational_metrics`/`render_prometheus`); `api.rs` request recording; `api/metrics.rs`; `present.rs`; helper `main.rs` `record_helper_run`; `store.rs` v17 `helper_state`; `docs/deployment.md` | `metrics::tests::api_metrics_group_normalize_and_count_failures`; `store::tests::v16_database_migrates_to_v17_with_resource_limits_and_helper_state`; `api::tests::metrics_are_root_only_and_count_active_throttles`; `scripts/integration.sh` metrics/Prometheus rehearsal |
| I33 | Per-user resource policy is validated package/override data; helper writes root-owned standard systemd `user-<uid>.slice.d/50-r3panel.conf` drop-ins and per-user unit `Slice=` drop-ins with cgroup CPU/memory/swap/IO/task limits for Dufs/files services, prunes legacy custom slices and stale owned drop-ins without touching unrelated operator files; numeric `bandwidth_rate_kbps` shapes hosted HTTP responses via generated nginx `limit_rate` map | `packages.rs`; `control.rs`; `store.rs` v17 columns; `plan.rs` `slice_dropin`/`unit_slice_dropin`; helper `sync_slices`/`runtime_slice_properties`/`sync_map`; `map.rs` `$r3panel_rate`; `scripts/install.sh` unit templates/`limit_rate`; `scripts/uninstall.sh` drop-in/legacy slice cleanup; `docs/deployment.md` | `packages::tests`; `plan::tests::slice_dropin_renders_only_configured_cgroup_limits`, `slice_dropin_omits_unset_limits_and_swap_when_memory_unlimited`; helper `per_user_slice_and_rate_map_apply_package_limits_and_cleanup`; `scripts/integration.sh` cgroup/slice, second live limit update/clear, SFTP slice membership, and shaped-download rehearsal |
| I34 | Cron schedule is a root-owned include generated from validated SQLite jobs; each entry invokes fixed `systemd-run` argv for a transient unit inside `user-<uid>.slice` as the tenant uid with root-owned timeout/ulimit/log wrapper; disabled/stopped/deleted jobs are removed, legacy per-user crontabs are cleared, include cleanup runs on uninstall and activate/boot recreate volatile wrappers | `cron.rs` `ScheduledJob`/`render_schedule_file`; `config.rs` `cron_include`/`systemd_run_bin`; helper `sync_cron_schedule`/`validated_user_cron`/`write_cron_include`/`clear_crontab`; `scripts/install.sh` config/sandbox; `scripts/uninstall.sh` include cleanup; `docs/deployment.md` | `cron::tests::validates_and_renders_commands`; helper `provision_syncs_keys_databases_and_crontab`, `invalid_stored_cron_job_fails_provisioning`, `stopped_user_keeps_file_services_and_clears_crontab`, `stopping_removes_the_pool_ready_and_crontab`; `scripts/integration.sh` cron dispatcher/unit slice/log rehearsal |
| I35 | WebUI is a static prebuilt asset set served root-owned on the panel HTTPS server only; strict self-only CSP, no inline scripts/styles, no CDN assets, no Node runtime; SPA fallback is below `/v1/`, `/files/` and Adminer; browser uses the same `/v1/` cookie+CSRF contract; WebUI actions/fields and checked-in OpenAPI snapshot stay aligned | `web/` build, `scripts/install.sh` `security-headers.conf`/static locations, `scripts/integration.sh`, `web/scripts/parity.mjs`, `src/parity.rs` | `parity::web_openapi_snapshot_matches_generated_document`, `parity::web_build_is_wired_into_the_static_installer`, `scripts/integration.sh` static UI/header/asset/deep-link checks, `web npm run check` |
| I36 | Update requests and latest-version checks are unprivileged intent only, even from the root dashboard: CLI `r3panel update <X.Y.Z>` and root-only API/WebUI `POST /v1/update` (`target_version`, `confirm:true`) validate the version, audit `update.request`, insert one active-allowed `update_jobs` row (schema v18), and write an empty `update.req` marker; CLI `update check` and root-only API/WebUI `POST /v1/update/check` audit `update.check.request`, set the singleton `update_check` row (schema v21) pending, and write an empty `update-check.req` marker; the panel has no outbound network. The root helper drains tenant work, reads/validates/atomically claims jobs/checks from SQLite, ignores marker content, invokes fixed worker argv (`--helper-job ... --version ...` or `--check-latest`), and removes stale/malformed markers. The fixed shell worker resolves the latest published release and helper records the validated version; terminal/check failure is audited. `GET /v1/update` (root-only) reports current version, latest version, check state and latest job. | `migrations/0018.sql`, `migrations/0021.sql`; `store.rs` update job/check methods; `control.rs` `request_update`/`request_update_check`/`complete_update_check`; `api/update_handlers.rs`; `queue.rs` update/check markers; `bin/r3panel/update.rs`; `bin/r3panel-helper/main.rs` `claim_update_check`/`run_update_check`/`claim_update_job`; `docs/deployment.md` §18 | `store::tests::update_jobs_allow_one_active_and_finish_once`, `update_check_lifecycle_conflicts_and_preserves_last_known_version`; `queue::tests::update_request_marker_is_separate_from_tenant_queue`, `update_check_marker_is_separate_from_update_and_tenant_queues`; `api::tests::root_update_endpoints_queue_check_and_update_job`; `cli_parity` update request/status/check/info/progress/record and unprivileged checks; helper `update_job_is_claimed_from_queue_marker_and_recorded_once`, `update_check_is_claimed_from_queue_marker_and_recorded_once`; `parity::update_script_is_wired_for_signed_safe_updates`; integration helper mock job/check and real `--check-latest` |
| I37 | Update worker is signed and non-disruptive: root-only `r3panel-update` (helper-job, `--check-latest`, or root maintenance mode) verifies pinned Ed25519 `SHA256SUMS.sig` + tarball SHA-256, rejects unsafe archive paths/symlinks and downgrades, installs only binaries/updater/static WebUI/root-owned Adminer wrapper + theme JS/CSS downloaded from the CI-validated latest `main` of the public theme repo and marker-checked before activation plus latest digest-verified Adminer/Dufs upstream files, takes root-only backup, preflights migrations on a state copy, stops only r3panel control-plane units (never itself in helper mode; drains via fixed helper `drain`), runs live `init`, health-checks `/v1/health`, records in-progress stage updates via `update progress` and terminal stage/backup/error in `update_jobs`, auto-rolls back failures and supports explicit rollback; helper sandbox writes only fixed control-plane/backup/staging paths; nginx/php-fpm/MariaDB/cron/sshd/Dufs/hosted units are never touched; release CI signs/verifies assets | `scripts/update.sh`; `scripts/install.sh` updater/key/helper sandbox/tmpfiles + manifest; `scripts/uninstall.sh` purge; `scripts/release-key.pub.pem`; `.github/workflows/release.yml`; `scripts/integration.sh`; `docs/deployment.md` §18 | `parity::update_script_is_wired_for_signed_safe_updates`, `parity::release_workflow_signs_release_checksums_with_pinned_key`, `scripts/integration.sh` dry-run/tamper/signature/downgrade/live-update/rollback/PID-unchanged, real `--check-latest`, and CLI-helper-job progress/check rehearsal, local systemd helper sandbox success/failure-job check |

## Trust boundaries

| Boundary | Untrusted input | Validation | Privilege on the other side |
|---|---|---|---|
| internet → nginx | HTTP request | `scripts/install.sh` / `/etc/nginx/r3panel/site.conf`, map lookup, readiness file | nginx worker `r3panel-web` |
| nginx → panel API | HTTP JSON, cookie, CSRF header | `http.rs` bounds, `auth.rs`, `api.rs` assignment check | panel uid |
| panel → SQLite | CLI and API commands | parsers, `users`/`domains` validators, SQL constraints | none |
| panel → queue | file name/content | `queue::request_id`, owner-only dir, size cap | helper (root) |
| nginx log → helper | JSON log lines | `bandwidth.rs` bounds/malformed-skip, regular-file/no-symlink log path, per-line attribution, bounded read per run, transactional usage+cursor | helper (root) |
| panel → TLS/nginx config | none | panel has no access | — |
| helper → OS | SQLite rows, queue names | `render_checked`, derived targets, fixed argv | root |
| user → files/DB | user application | uid, permissions, `open_basedir`, DB grants | user |
| internet → SFTP | SSH key line, SFTP paths | OpenSSH publickey, chroot, `internal-sftp -d /id`, root-owned keys, no forwarding/TTY | user uid |
| internet/WebDAV → nginx `/files/` | HTTP cookie/Basic, path `/files/<id>/...` | `auth_request` session/Basic + throttle + user assignment; derived socket path; Dufs user uid | user uid |
| panel DB → helper keys/sshd | public_key/fingerprint rows | helper re-parses key, fingerprint equality, id-only sshd Match rendering, `sshd -t` + rollback | root |
| CLI/panel state/root API → helper | `update_jobs`/`update_check` rows + empty `update.req`/`update-check.req` trigger markers | root-only API + CSRF/auth, version/state-owner validation, one active job/check, helper reads validated DB rows, ignores marker content, fixed worker argv/path, drops DB handle before update worker | root helper / root worker |
| release assets → r3panel-update | downloaded/local tarball, SHA256SUMS, SHA256SUMS.sig, GitHub releases list for latest-version check | HTTPS, pinned Ed25519 signature verify, SHA-256 check, archive path/type checks, staged version check, flock, semver validation | root worker |

## Privileged surface

Everything here runs as root and deserves line-by-line review:

| Location | What it can do | Why it is bounded |
|---|---|---|
| `r3panel-helper` `main`/`run` | dispatch two commands | root check, fixed commands |
| `Runner::exec`/`output`/`sql` | run fixed programs | argv arrays, no shell, no caller strings |
| `converge` | choose state transition | state read from DB, validated |
| `provision`/`ensure_user`/`ensure_tree`/`ensure_quota` | users, tree, quota | derived roots, no-follow anchored paths, uid/gid check |
| `write_pool`/`sync_cron_schedule`/`write_cron_include` | root-owned config, user wrapper, root cron include | templates from validated values, anchored no-follow runtime dirs, atomic rename, validated/quoted fixed cron argv |
| `sync_slices`/`runtime_slice_properties` | root-owned systemd slice/unit drop-ins and active-slice controls | validated numeric limits, owned `50-r3panel.conf` only, fixed property assignments |
| `write_authorized_keys`/`remove_authorized_keys` | root-owned authorized_keys files | anchored root-owned dir, key re-validation/fingerprint match, no-follow write |
| `sync_sshd` | generated sshd Match include + reload | ids only, path validation, `sshd -t` before reload with rollback |
| `ensure_run_dir`/`disable_files` | runtime dirs, Dufs/socket/proxy units | derived ids, fixed unit names, `0510` dir + `0700` backend, root-owned public socket |
| `sync_map`/`map::write` | routing policy | host grammar, derived targets, only root-verified rows, atomic rename |
| `verified.rs` | DNS proof store | root-only directory, exact user+token match |
| `delete`/`purge` | remove tree/DB/identity | id from DB, trash path derived |
| embedded units/tmpfiles in `scripts/install.sh` | unit definitions | static, reviewed |
| `scripts/update.sh` (`r3panel-update`) | replace control-plane binaries/updater/WebUI, run `r3panel init`, restart only r3panel units, resolve latest published version | root-only worker, `flock`, pinned signature + SHA-256, root-owned extraction, fixed paths, root-only backups, migration preflight, `/v1/health` check, automatic rollback; helper-job mode skips stopping helper, records stage/results, no hosted-service commands; `--check-latest` is read-only HTTPS GitHub API |
| `r3panel-helper` update claim + spawn | claim pending update job/check, audit, spawn fixed `/usr/local/sbin/r3panel-update --helper-job ID --version V` or `--check-latest` | validates stored version, atomic claim, removes empty trigger marker, drops store/runner before update spawn, fixed argv/path, no marker content read; helper sandbox limited ReadWritePaths; check result re-validated as `X.Y.Z` |
| `r3panel update` / `update record` / `update progress` / `update info` CLI | create local update job/check/status/progress/result state | state owner; version/status/stage/path length validation, one active job/check, empty trigger markers, audit rows; root API endpoints enforce root+CSRF and never execute network/root work |

The panel itself must never appear in this table. If a change moves panel code
into a privileged path, that is a finding.

## Attack-class checklist

| Class | Question to ask | Where to look |
|---|---|---|
| Confused deputy | Can a less-trusted component choose a target for a more-privileged one? | map, helper argv, systemd units |
| Arbitrary file read / traversal | Can `root`, `ready` or a path escape its user? | `map.rs`, `site.conf`, `files.rs` |
| Cross-user routing | Can host A be served by user B's root/socket? | `sync_map`, domains table, DNS proof store |
| Wildcard scope | Can a wildcard claim a TLD, or shadow a more specific binding? | `domains.rs` base/wildcard rules; nginx exact-before-wildcard |
| SSRF | Can a target become an arbitrary socket or address? | `map.rs` (targets derived), helper |
| Target injection | Can data become policy without validation? | `render_checked`, `domains::normalize` |
| Resolver output abuse | Can a long, malformed or escaped TXT answer bypass or exhaust verification? | `txt.rs` bounds, exact match, fuzz target `txt` |
| Symlink escape | Can a user symlink expose another path? | `disable_symlinks`, rehearsal |
| TOCTOU | Is a file validated then reopened? | `map::write`, queue `pending`, tree moves |
| Privilege escalation | Can the panel become root? | units, queue, generated files |
| Secret leakage | Do tokens/passwords reach SQLite, logs, argv? | schema, `Runner` logs, errors |
| Resource exhaustion | Can a user or panel exhaust the host? | quotas, cgroups, queue size, nginx limits |

## Residual risks

Documented in SECURITY.md: cross-user hostname binding by a compromised panel
(until domain ownership verification), the nginx worker's read access to all
user trees, and nginx/kernel vulnerabilities.

## Verification commands

```sh
./scripts/ci.sh                                   # shell syntax, fmt, tests, clippy, deps
systemd-analyze verify /etc/systemd/system/r3panel-*.service # unit syntax
nginx -t                                        # with scripts/install.sh configs
cd fuzz && cargo +nightly fuzz run domains -- -max_total_time=60
```

The fuzz job runs weekly in CI with a 180-second budget per target.

## Findings log

| ID | Date | Finding | Severity | Resolution | Evidence |
|---|---|---|---|---|---|
| F-001 | 2026-12-13 | Panel authored the nginx map; a panel compromise could select `/` or another user's socket (confused deputy) | critical | helper now authors the map; targets derived; panel writes intent only | ADR-035, `map::render_checked` tests, rehearsal |
| F-002 | 2026-12-13 | Static symlink in a user tree could expose files | high | `disable_symlinks on`; verified body is the app, not the target | rehearsal |
| F-003 | 2026-12-13 | User tree unreadable by nginx (403) | medium | tree `2750` with group `r3panel-web` | rehearsal |
| F-004 | 2026-12-13 | `/run` noexec broke user cron | low | unit runs the wrapper through `/bin/sh` | rehearsal |
| F-005 | 2026-12-13 | Domain add was not idempotent after a map write failure | low | same-owner retry accepted | code review |
| F-006 | 2026-12-13 | Purge left the Unix user/group behind | low | `userdel`/`groupdel` on purge | rehearsal |
| F-007 | 2026-12-13 | Helper sandbox blocked FPM logging and nginx socket creation | low | four documented exceptions | ADR-034 |
| F-008 | 2026-12-13 | Panel could have replaced the static nginx site block | high | `site.conf` root-owned; panel has no write access | scripts/install.sh |
| F-009 | 2026-12-13 | Map file writable by the panel | critical | map dir root-owned; panel write denied | rehearsal |
| F-010 | 2026-12-13 | A compromised panel could bind any hostname to any user (cross-user binding) | medium | DNS TXT verification; proof stored root-only; panel status advisory only | ADR-036, helper verification tests |
| F-011 | 2026-12-13 | Storing `verified` in the panel database would be forgeable by a compromised panel | high | proof moved to `/var/lib/r3panel-verified` (root `0700`, DB `0600`); map reads only that store | `verified.rs` tests; rehearsal forge test |
| F-012 | 2026-12-13 | Rehearsal resolver under `/root` was hidden by `ProtectHome` | low | test resolver moved to `libexec`; real resolvers live in `/usr/bin` | rehearsal |
| F-013 | 2026-12-13 | A verified host kept routing forever after its DNS record changed | medium | 30-day re-validation with a 24-hour grace; sustained failure revokes | revalidation tests; rehearsal `rr.test` |
| F-014 | 2026-12-13 | Wildcard map keys were ignored because nginx needs `hostnames;` | medium | generated maps include `hostnames;`; exact-over-wildcard and apex behaviour verified | `map::tests::wildcard_and_idn_rows_render`; rehearsal `*.wild.test` |
| F-015 | 2026-12-14 | Root helper trusted `users.root` from panel-writable SQLite | critical | helper derives root from `user_root/id`; mismatch rejected | `tampered_user_root_is_rejected_without_touching_it` |
| F-016 | 2026-12-14 | Root helper followed symlinks in panel/user-writable runtime and tree paths, including removal | critical | anchored `openat2` with `RESOLVE_BENEATH \| RESOLVE_NO_SYMLINKS`; anchored recursive removal; `0510` runtime dirs | `symlinked_run_directory_is_rejected`, `ready_and_cron_symlinks_are_rejected`, `symlinked_user_tmp_is_rejected`, `remove_tree_does_not_follow_nested_or_top_level_symlinks` |
| F-017 | 2026-12-14 | Existing Unix account could have the wrong uid/gid | high | `ensure_user` parses `getent passwd` and fails on mismatch | `existing_user_must_match_the_user_identity` |
| F-018 | 2026-12-14 | Pool directory could be panel-writable | medium | root-owned, non-group/other-writable pool directory check plus symlink-safe anchor writes | `pool_directory_must_be_root_owned_and_not_group_writable` |
| F-019 | 2026-12-14 | User SFTP accounts created by `useradd --system` are shadow-locked, so OpenSSH rejects public-key login | high | helper unlocks account password field to `*` while sshd disables password/keyboard-interactive auth | helper `ensure_user`/`unlock_ssh_account`; rehearsal SFTP put |
| F-020 | 2026-12-14 | Dufs cannot natively accept systemd `LISTEN_FDS`; binding directly in the `0510` runtime dir would fail or weaken permissions | high | Dufs binds `dufs/dufs.sock` in a `0700` user-private dir; systemd socket owns public `files.sock` root:`r3panel-web` `0660`; `systemd-socket-proxyd` bridges on demand | unit templates; helper tests; nginx auth_request rehearsal |
| F-021 | 2026-12-14 | Panel Basic credentials for WebDAV could be replayed by local clients or forwarded to Dufs | high | nginx verifies via `auth_request` (shared throttle + user assignment), strips `Authorization` before Dufs, public socket is group-restricted | `files_authorize_accepts_cookie_and_basic_with_user_scope`, `basic_auth_shares_login_throttling`; nginx rehearsal backend saw `auth=None` |
| F-022 | 2026-12-16 | Active rename maintenance did not block concurrent password/role/disabled/display-name updates, allowing external OS/DB state to diverge from SQLite | high | shared `control` mutations reject active rename jobs; API regression asserts 409 for every `PATCH /v1/users/<id>` mutation | `reject_active_rename`; `api::tests::admin_rename_is_root_only_explicit_and_queued_as_maintenance` |
| F-023 | 2026-12-16 | Post-commit rename cleanup failures were overwritten with stale pending job fields, making retries lose `state_committed` and backup path | high | pending rename path now propagates without overwriting stored progress; regression verifies cleanup retry completes the job | `rename_cleanup_failure_after_commit_is_retried_not_overwritten` |
| F-024 | 2026-12-16 | JSON login accepted arbitrarily long/control usernames as throttle-table subjects; helper crontab removal warned on absent crontabs | medium | `login_key` bounds to 1-128 printable non-control characters before throttle storage; helper removes crontabs quietly when absent | `api::tests::login_rejects_oversized_or_control_usernames_without_storing_throttle`; helper tests |
| F-025 | 2026-12-16 | Installer upgrade raced running helper/timer while replacing binaries/config, reset host-specific config keys, did not reload active nginx, and started no helper convergence | high | installer stops panel units first, merges recognized config keys with `0600` pre-upgrade backup recorded in manifest, validates `nginx -T` includes the conf.d drop-in, reloads nginx, starts `r3panel-helper.service` | `scripts/install.sh`; `parity::installer_upgrade_stops_units_preserves_config_and_validates_nginx`; old-server upgrade rehearsal |
| F-026 | 2026-12-16 | `GET /v1/metrics` OpenAPI route metadata claimed public/no-error while handler is root-only JSON | low | route metadata now session-auth with documented 401/403; Prometheus route remains public | `api::tests::openapi_is_valid_and_covers_every_route`, `metrics_are_root_only_and_count_active_throttles` |
| F-027 | 2026-12-16 | Scoped API-token feature audit: secret storage/leakage, scope/role escalation, CSRF bypass scope, token management via token, expired/revoked/disabled owners, Dufs/WebDAV method scope and nginx header propagation | no findings | Implemented hashed 256-bit tokens, explicit consent scopes, session-only management/password/logout, 401/403 fail-closed behavior, Dufs auth_request method header and integration rehearsal | `tokens::tests`; `api::tests::api_tokens_are_hashed_scoped_and_session_managed`, `file_tokens_enforce_read_write_scopes_and_basic_auth`; `store::tests::api_tokens_store_hashes_scopes_expiry_and_cascade`; integration `scoped API tokens` block |
| F-028 | 2026-12-17 | Observability and resource-isolation feature audit: metric cardinality/privacy, helper state persistence, slice file ownership/cleanup, non-numeric injection, rate-map pressure and shared-service limits | no findings | Added route-pattern API counters, persisted helper state, root-owned generated slices with deletion/uninstall cleanup, validated numeric limits, nginx `limit_rate` map, explicit documentation of PHP-FPM/cron shared-daemon scope; integration rehearsal covers live slice and shaped download | `metrics::tests`; `api::tests::metrics_are_root_only_and_count_active_throttles`; helper `per_user_slice_and_rate_map_apply_package_limits_and_cleanup`; `plan::tests::slice_unit_renders_only_configured_cgroup_limits`; integration `per-user cgroup slice limits` and metrics blocks |
| F-029 | 2026-12-19 | Standard user-slice refactor audit: drop-in path/ownership/symlink handling, cleanup scope for unrelated user/unit drop-ins, legacy custom-slice migration, swap bypass of `MemoryMax`, live reload and honest PHP/cron coverage | no findings | Replaced custom `r3panel-user-*.slice` with root-owned `user-<uid>.slice.d/50-r3panel.conf` and per-unit `Slice=user-<uid>.slice` drop-ins; `MemorySwapMax=0` with memory limits; cleanup only `50-r3panel.conf`/empty generated dirs and prunes legacy slices; helper updates only changed drop-ins; integration asserts cgroup membership, cgroup controls, legacy slice absence and uninstall cleanup | `plan::tests::slice_dropin_renders_only_configured_cgroup_limits`, `slice_dropin_omits_unset_limits_and_swap_when_memory_unlimited`; helper `per_user_slice_and_rate_map_apply_package_limits_and_cleanup`; integration `per-user cgroup slice limits` |
| F-030 | 2026-12-20 | Cron slice coverage and live resource-control audit: root cron line injection/percent handling, duplicate dispatch/overlap, root-owned wrapper ownership, stop/rename/delete cleanup, legacy crontab migration/double-run, live cgroup updates/clears, SFTP slice membership, PHP-FPM scope decision | no findings | Root cron include contains validated schedule/numeric ids/quoted paths running fixed `systemd-run` transient units in `user-<uid>.slice`; wrappers remain root-owned with timeout/ulimit/log; migration clears legacy crontabs; wrapper writes/renames are anchored; live slice update uses daemon-reload plus active runtime properties and clear resets; integration verifies cron/SFTP cgroup membership and live update/clear; PHP-FPM remains intentionally shared with honest documentation | `cron::tests`; helper `provision_syncs_keys_databases_and_crontab`, `per_user_slice_and_rate_map_apply_package_limits_and_cleanup`, `stopped_user_keeps_file_services_and_clears_crontab`; `safe_fs::tests::optional_read_and_rename_are_anchored`; `scripts/integration.sh` cron/SFTP/live-slice blocks |

| F-032 | 2026-12-23 | CLI/helper update-job audit: unprivileged job/queue marker privilege boundary, helper self-stop/DB-handle races, helper sandbox write scope, marker command/path injection, result recording/audit, stale job/rollback behavior, hosted-service isolation | no findings | Added local unprivileged `update_jobs` (schema v18) + empty trigger marker, atomic claim/version validation, helper drops DB handle before fixed-argv worker, helper-job worker mode skips self-stop and drains via fixed `drain`, helper sandbox ReadWritePaths fixed, result recorded through validated CLI command; local systemd helper success/failed-rollback E2E and CI integration mock job cover path | `migrations/0018.sql`; `src/store.rs`; `src/control.rs`; `src/queue.rs`; `src/bin/r3panel/update.rs`; `src/bin/r3panel-helper/main.rs`; `scripts/update.sh`; `scripts/install.sh`; `scripts/integration.sh`; helper/CLI/queue/store tests |
| F-033 | 2026-12-28 | Root dashboard update/check review: root-only GET/POST update endpoints, CSRF/root/token scopes, one active job/check conflicts, no panel network, empty markers, helper fixed-argv check/update, validated latest version, live progress stages, audit coverage, OpenAPI/CLI/TUI/WebUI parity | no findings | Added schema-v21 singleton `update_check`, helper `--check-latest` path, root API/WebUI dashboard controls with polling, `update progress` stage recording, CLI/TUI parity coverage and API/helper/integration tests; kept panel network-isolated and update worker signed/preflighted/rollback-capable | `migrations/0021.sql`; `src/api/update_handlers.rs`; `src/bin/r3panel-helper/main.rs`; `scripts/update.sh`; `web/src/pages/DashboardPage.tsx`; `docs/deployment.md` §18 |

## Finding template

```
ID: F-0NN
Date:
Invariant: I?
Class: confused deputy | traversal | cross-user | SSRF | symlink | TOCTOU | ...
Severity: critical | high | medium | low
Reproduction:
Observed:
Expected:
Fix:
Test added:
Documentation updated:
```

## Maintenance

- Add a finding row for every audit, including "no findings" with the scope.
- Update the version and date at the top when an audit completes.
- If an invariant gains a new enforcement point, list it; if a test is removed,
  the invariant is unverified until replaced.
