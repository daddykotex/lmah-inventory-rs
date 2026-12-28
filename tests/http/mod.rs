//! Shared by every integration test crate; each one uses only part of it.
#![allow(
    dead_code,
    reason = "each test crate uses only some of the shared helpers"
)]

#[cfg(test)]
pub mod helpers;
