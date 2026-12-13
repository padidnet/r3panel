# Rules

These are enforced in review and, where possible, by CI.

## Shape

- **Flat**: every module has one responsibility. No traits for "providers", no
  generics over storage, no async abstraction layers.
- **Size**: a module stays under 800 lines; a function under 60 lines. The
  budget script fails the build otherwise.
- **Total**: `src/` stays under 6000 lines. Growth requires deleting something
  or an explicit decision in `DECISIONS.md`.
- **No `unsafe`**: `#![forbid(unsafe_code)]` in the library.
- **No `build.rs`**, no proc macros beyond `serde` derives.

## Dependencies

- At most 12 direct dependencies (`scripts/deps.sh`).
- Every dependency needs a written reason in the pull request.
- Prefer the standard library. `rusqlite` is accepted because SQLite itself is
  the audited part.
- `cargo-deny` checks advisories, licenses and duplicate versions.

## Errors

- One error enum per module, implementing `Display` and `Error`.
- No `anyhow`/`eyre` in request or state paths.
- Fail closed: unknown configuration key, unknown state, unknown tenant and
  invalid input are errors, never defaults.
- Error messages never contain tokens, secrets or request bodies.

## Input and paths

- Never accept an absolute path from a caller.
- Validate identifiers before they become a path, a SQL key or a systemd
  instance name.
- No shell. Process launches use fixed argv arrays.
- Bound every read: configuration size, line length, path length.

## Naming

- System object names are built only in `names.rs` from the immutable id. No other module may
  concatenate a database, unit, socket or path name, and usernames never appear
  in one.
- Pattern: `r3` + purpose + immutable tenant id, separator by target (`/`, `_`, `-`/`@`).

## Privilege

- Only `r3-install` runs as root. It takes typed arguments, never paths, never
  shell input, and reads no network.
- The panel writes data, never logic: no unit files, no nginx directives, no
  php-fpm pools.

## Databases

- One MariaDB account per tenant, named `r3_<id>`, authenticated by
  `unix_socket`. No shared account, ever.
- Grants are scoped to the tenant's own database; no global privileges.
- The panel stores no database password. A password account is an explicit,
  logged opt-in for applications that require TCP.

## Naming and comments

- Names say what the thing is, not how it is implemented.
- Comments explain *why*, never *what*.
- Every module starts with a `//!` paragraph stating its responsibility and the
  boundary it enforces.
- Public items are documented; `missing_docs` is denied.

## Tests

- Policy functions have unit tests, including the rejection cases.
- State transitions are tested against a real SQLite database.
- Generated configuration is tested by parsing/validating it, not by string
  comparison alone.
- Security-relevant parsing gets property tests or a fuzz target.

## Commits

- One concern per commit; the message states the invariant it protects when the
  change is security-relevant.
- Formatting and lint are CI gates, not review comments.

## Review checklist

1. Can any input reach a path, SQL statement, shell, unit file or Caddy config
   without validation?
2. Does a failure leave state half-written?
3. Is a new dependency justified and minimal?
4. Is the code in the right module, and did the module stay under budget?
5. Would a reader new to the file understand the boundary it enforces?
