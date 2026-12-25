// SPDX-License-Identifier: MIT

//! User settings, read once when a game creates its Vulkan device.
//!
//! Settings live in `frametrace.toml`, in a `frametrace` directory under `$XDG_CONFIG_HOME` or
//! `~/.config`. The file is optional, and so is every key in it:
//!
//! ```toml
//! [overlay]
//! enabled  = true
//! position = "top-left"
//! opacity  = 0.86
//! ```
//!
//! Only this subset of TOML is read: section headers, and keys with a string, number or boolean
//! value. That is all the settings need, and it keeps a TOML parser out of every game.

#![forbid(unsafe_code)]

use std::{
    env,
    fs,
    path::PathBuf, //
};

/// Names the settings file directly, in place of the default location.
const FILE_VARIABLE: &str = "FRAMETRACE_CONFIG";
/// Setting this to [`OVERLAY_OFF`] turns the HUD off, whatever the file says.
const OVERLAY_VARIABLE: &str = "FRAMETRACE_OVERLAY";
/// The value of [`OVERLAY_VARIABLE`] that turns the HUD off.
const OVERLAY_OFF: &str = "0";

/// The section of the settings file that describes the HUD.
const OVERLAY_SECTION: &str = "overlay";
/// Opacity of the HUD's background in the design.
const DEFAULT_OPACITY: f32 = 0.86;

/// Where on the screen the HUD goes, along one axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Anchor {
    /// At the left or top edge.
    Start,
    /// Halfway.
    Center,
    /// At the right or bottom edge.
    End,
}

/// The settings of the HUD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Config {
    /// Whether the HUD is drawn. The layer measures either way.
    pub(crate) overlay: bool,
    /// Where the HUD goes horizontally.
    pub(crate) horizontal: Anchor,
    /// Where the HUD goes vertically.
    pub(crate) vertical: Anchor,
    /// Opacity of the HUD's background, from 0.0 to 1.0.
    pub(crate) opacity: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            overlay: true,
            horizontal: Anchor::Start,
            vertical: Anchor::Start,
            opacity: DEFAULT_OPACITY,
        }
    }
}

impl Config {
    /// Reads the settings file and the environment. A missing file means default settings.
    ///
    /// Performs file I/O, so it belongs to start-up.
    pub(crate) fn load() -> Self {
        let mut config = settings_file()
            .and_then(|path| fs::read_to_string(path).ok())
            .map_or_else(Self::default, |text| Self::parse(&text));

        if env::var_os(OVERLAY_VARIABLE).is_some_and(|value| value == OVERLAY_OFF) {
            config.overlay = false;
        }
        config
    }

    /// Reads settings from the `text` of a settings file.
    ///
    /// A line that is not understood is skipped, so that a typing mistake costs one setting and
    /// not the whole file.
    fn parse(text: &str) -> Self {
        let mut config = Self::default();
        let mut section = "";

        for line in text.lines() {
            // No value the settings take contains a `#`, so everything after one is a comment.
            let line = line.split('#').next().unwrap_or_default().trim();

            if let Some(header) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                section = header.trim();
            } else if let Some((key, value)) = line.split_once('=')
                && section == OVERLAY_SECTION
            {
                config.set(key.trim(), value.trim().trim_matches('"'));
            }
        }

        config
    }

    /// Applies one key of the overlay section. An unknown key or a bad value changes nothing.
    fn set(&mut self, key: &str, value: &str) {
        match key {
            "enabled" => {
                if let Ok(enabled) = value.parse() {
                    self.overlay = enabled;
                }
            }
            "opacity" => {
                if let Ok(opacity) = value.parse::<f32>()
                    && opacity.is_finite()
                {
                    self.opacity = opacity.clamp(0.0, 1.0);
                }
            }
            "position" => {
                if let Some((horizontal, vertical)) = position(value) {
                    self.horizontal = horizontal;
                    self.vertical = vertical;
                }
            }
            _ => {}
        }
    }
}

/// Returns the horizontal and vertical anchor that a position name stands for.
fn position(name: &str) -> Option<(Anchor, Anchor)> {
    Some(match name {
        "top-left" => (Anchor::Start, Anchor::Start),
        "top-center" => (Anchor::Center, Anchor::Start),
        "top-right" => (Anchor::End, Anchor::Start),
        "middle-left" => (Anchor::Start, Anchor::Center),
        "center" => (Anchor::Center, Anchor::Center),
        "middle-right" => (Anchor::End, Anchor::Center),
        "bottom-left" => (Anchor::Start, Anchor::End),
        "bottom-center" => (Anchor::Center, Anchor::End),
        "bottom-right" => (Anchor::End, Anchor::End),
        _ => return None,
    })
}

/// Returns where the settings file is expected.
fn settings_file() -> Option<PathBuf> {
    if let Some(file) = env::var_os(FILE_VARIABLE) {
        return Some(file.into());
    }

    let directory = env::var_os("XDG_CONFIG_HOME")
        .filter(|directory| !directory.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;
    Some(directory.join("frametrace").join("frametrace.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn given_a_settings_file_when_parsed_then_the_overlay_section_is_applied() {
        let text = r#"
            # Where the HUD goes.
            [overlay]
            position = "bottom-right"   # away from the boost meter
            opacity  = 0.5

            [limiter]
            enabled = false
        "#;

        let config = Config::parse(text);

        assert_eq!(
            config,
            Config {
                overlay: true,
                horizontal: Anchor::End,
                vertical: Anchor::End,
                opacity: 0.5,
            }
        );
    }

    #[test]
    fn given_values_that_make_no_sense_when_parsed_then_the_defaults_stay() {
        let text = "[overlay]\nposition = \"upstairs\"\nopacity = lots\nenabled = maybe\n";

        assert_eq!(Config::parse(text), Config::default());
    }
}
