//! r3panel: a minimal, auditable multi-tenant control panel.
//!
//! The library is the whole program. The `r3panel` binary is a thin command
//! line front end over these modules. The only listener is a unix socket for
//! the operator API; it never opens a TCP socket.
//!
//! Layering is deliberate and flat:
//!
//! - [`config`] parses the one configuration file.
//! - [`store`] owns SQLite state; [`accounts`] owns users and sessions.
//! - [`control`] holds tenant/domain mutations shared by the CLI and API.
//! - [`hosting`], [`quota`], [`files`], [`names`] and siblings hold policy rules.
//! - [`auth`], [`http`], [`api`] and [`serve`] implement the unix-socket API.
//!
//! Configuration generation lives in [`plan`] and [`map`] as pure functions
//! from validated values to text, with no shell and no string concatenation of
//! untrusted input.

#![forbid(unsafe_code)]

pub mod accounts;
pub mod api;
pub mod apps;
pub mod auth;
pub mod backups;
pub mod bandwidth;
mod base64;
pub mod config;
pub mod control;
pub mod cron;
pub mod databases;
pub mod domains;
pub mod files;
pub mod hosting;
pub mod http;
pub mod keys;
pub mod map;
pub mod metrics;
pub mod modes;
pub mod names;
pub mod os_password;
pub mod packages;
pub mod php;
pub mod php_runtime;
pub mod plan;
pub mod present;
pub mod queue;
pub mod quota;
pub mod rewrites;
pub mod secrets;
pub mod serve;
pub mod store;
pub mod system;
pub mod tls;
pub mod token;
pub mod tokens;
pub mod totp;
pub mod tui;
pub mod txt;
pub mod update_job;
pub mod usage;

#[cfg(test)]
mod parity;
