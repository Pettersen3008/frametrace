// SPDX-License-Identifier: MIT

//! Where the settings live.
//!
//! The layer and the `frametrace` command are separate programs that must agree on this, so both
//! compile this one file.

use std::{
    env,
    path::PathBuf, //
};

/// Names the settings file directly, in place of the default location.
pub(crate) const FILE_VARIABLE: &str = "FRAMETRACE_CONFIG";

/// Returns where the settings file is expected: `frametrace/frametrace.toml` under
/// `$XDG_CONFIG_HOME` or `~/.config`, unless [`FILE_VARIABLE`] names another file.
///
/// Returns `None` if the environment names no home directory either.
pub(crate) fn settings_file() -> Option<PathBuf> {
    if let Some(file) = env::var_os(FILE_VARIABLE) {
        return Some(file.into());
    }

    let directory = env::var_os("XDG_CONFIG_HOME")
        .filter(|directory| !directory.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;
    Some(directory.join("frametrace").join("frametrace.toml"))
}

/// Returns the marker file that hides the HUD while it exists: `hidden`, next to the settings
/// file.
///
/// Hiding is a switch that a hotkey flips many times a session. Keeping it out of the settings
/// file means flipping it never rewrites what the user wrote there.
pub(crate) fn hidden_marker() -> Option<PathBuf> {
    Some(settings_file()?.with_file_name("hidden"))
}
