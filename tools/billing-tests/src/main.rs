//! Runs the database, billing and backup unit tests on any OS.
//!
//! The Tauri crate cannot be built without GTK/WebKitGTK, which keeps the tests of the money
//! logic locked to Windows. These modules have no Tauri dependency, so including them by path
//! gives every contributor (and a plain Linux CI job) the same safety net.

#[path = "../../../src-tauri/src/core.rs"]
mod core;

#[path = "../../../src-tauri/src/db.rs"]
mod db;

#[path = "../../../src-tauri/src/backup.rs"]
mod backup;

#[cfg(test)]
mod edge_cases;

fn main() {}
