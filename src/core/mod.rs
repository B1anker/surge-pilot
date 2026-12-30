//! Core domain ports, capability descriptors, and dependency-injection container.
//!
//! Following hexagonal / ports-and-adapters architecture:
//! - `ports` defines orthogonal, `Send + Sync` capability traits that UI and
//!   application workflows depend on (instead of calling global CLI / HTTP /
//!   filesystem functions directly).
//! - `services` wires concrete adapters (`Surge`, `mihomo`, `DesktopUpdater`)
//!   into `AppServices`, which is registered as a GPUI `Global` at startup and
//!   can be freely swapped with mocks in tests or extended with new backends.

pub mod ports;
pub mod services;

pub use services::AppServices;
