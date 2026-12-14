//! r3panel: a minimal, auditable multi-tenant control panel.
//!
//! The library is the whole program. The `r3panel` binary is a thin command
//! line front end over these modules; there is no network listener.
//!
//! Layering is deliberate and flat:
//!
//! - [`config`] parses the one configuration file.
//! - [`store`] owns SQLite state.
//! - [`tenants`], [`quota`] and [`files`] hold the policy rules.
//!
//! Configuration generation for Caddy, php-fpm and systemd will live in
//! sibling modules that follow the same rule: pure functions from validated
//! values to text, no shell, no string concatenation of untrusted input.

#![forbid(unsafe_code)]

pub mod config;
pub mod domains;
pub mod files;
pub mod map;
pub mod modes;
pub mod names;
pub mod plan;
pub mod queue;
pub mod quota;
pub mod store;
pub mod tenants;
pub mod token;
pub mod txt;
