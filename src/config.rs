// SPDX-License-Identifier: MIT

//! User settings.
//!
//! Settings live in `frametrace.toml` (see `paths`). The file is optional, and so is every key:
//!
//! ```toml
//! [overlay]
//! enabled  = true
//! preset   = "standard"
//! position = "top-left"
//! opacity  = 0.86
//! metrics  = ["fps", "frametime", "graph", "lows", "p99", "gpu", "cpu", "vram", "present", "spikes"]
//!
//! [limiter]
//! fps = 480
//!
//! # The same sections under `game.<name>` apply to one game only and win over the ones above.
//! # The name is the game's Steam app ID, or the name of its program without `.exe`.
//! [game.252950.limiter]
//! fps = 240
//! ```
//!
//! Only this subset of TOML is read: section headers, and keys with a string, number, boolean or
//! one-line list value. That is all the settings need, and it keeps a TOML parser out of every
//! game.

#![forbid(unsafe_code)]

use std::{
    env,
    fs,
    path::PathBuf,
    time::SystemTime, //
};

use crate::paths;

/// Setting this to [`OVERLAY_OFF`] turns the HUD off, whatever the file says.
const OVERLAY_VARIABLE: &str = "FRAMETRACE_OVERLAY";
/// The value of [`OVERLAY_VARIABLE`] that turns the HUD off.
const OVERLAY_OFF: &str = "0";

/// The section of the settings file that describes the HUD.
const OVERLAY_SECTION: &str = "overlay";
/// The section of the settings file that describes the frame limiter.
const LIMITER_SECTION: &str = "limiter";
/// What the name of a section that applies to one game starts with.
const GAME_PREFIX: &str = "game.";
/// Opacity of the HUD's background in the design.
const DEFAULT_OPACITY: f32 = 0.86;

/// How much the HUD shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Preset {
    /// The frame rate alone.
    Minimal,
    /// One line of figures.
    Compact,
    /// The full panel.
    Standard,
}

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

/// The set of figures the HUD shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Metrics(u16);

impl Metrics {
    /// The frame rate.
    pub(crate) const FPS: Self = Self(1 << 0);
    /// The frame time.
    pub(crate) const FRAME_TIME: Self = Self(1 << 1);
    /// The frame-time graph.
    pub(crate) const GRAPH: Self = Self(1 << 2);
    /// The 1 % and 0.1 % lows.
    pub(crate) const LOWS: Self = Self(1 << 3);
    /// The 99th percentile frame time.
    pub(crate) const P99: Self = Self(1 << 4);
    /// GPU load and temperature.
    pub(crate) const GPU: Self = Self(1 << 5);
    /// CPU load and temperature.
    pub(crate) const CPU: Self = Self(1 << 6);
    /// Video memory.
    pub(crate) const VRAM: Self = Self(1 << 7);
    /// The present mode and the engine.
    pub(crate) const PRESENT: Self = Self(1 << 8);
    /// The latest spike.
    pub(crate) const SPIKES: Self = Self(1 << 9);

    /// No figures.
    const NONE: Self = Self(0);
    /// Every figure, which is what a file without a `metrics` key means.
    pub(crate) const ALL: Self = Self((1 << 10) - 1);

    /// The names the settings file uses for the figures.
    const NAMES: [(&'static str, Self); 10] = [
        ("fps", Self::FPS),
        ("frametime", Self::FRAME_TIME),
        ("graph", Self::GRAPH),
        ("lows", Self::LOWS),
        ("p99", Self::P99),
        ("gpu", Self::GPU),
        ("cpu", Self::CPU),
        ("vram", Self::VRAM),
        ("present", Self::PRESENT),
        ("spikes", Self::SPIKES),
    ];

    /// Returns whether every figure of `other` is in this set.
    pub(crate) const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns whether any figure of `other` is in this set.
    pub(crate) const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Returns the figures of both sets.
    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Reads a list such as `["fps", "graph"]`. Names that are not figures are skipped.
    ///
    /// Returns `None` if `list` is not a list at all.
    fn parse(list: &str) -> Option<Self> {
        let names = list.strip_prefix('[')?.strip_suffix(']')?;

        Some(
            names
                .split(',')
                .map(|name| name.trim().trim_matches('"'))
                .filter_map(|name| Self::NAMES.iter().find(|(known, _)| *known == name))
                .fold(Self::NONE, |set, &(_, metric)| set.union(metric)),
        )
    }
}

/// The settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Config {
    /// Whether the HUD is drawn. The layer measures either way.
    pub(crate) overlay: bool,
    /// How much the HUD shows.
    pub(crate) preset: Preset,
    /// Which figures the HUD shows, of the ones its preset has room for.
    pub(crate) metrics: Metrics,
    /// Where the HUD goes horizontally.
    pub(crate) horizontal: Anchor,
    /// Where the HUD goes vertically.
    pub(crate) vertical: Anchor,
    /// Opacity of the HUD's background, from 0.0 to 1.0.
    pub(crate) opacity: f32,
    /// The frame rate the limiter holds the game to. Zero means no limit.
    pub(crate) frame_limit: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            overlay: true,
            preset: Preset::Standard,
            metrics: Metrics::ALL,
            horizontal: Anchor::Start,
            vertical: Anchor::Start,
            opacity: DEFAULT_OPACITY,
            frame_limit: 0,
        }
    }
}

impl Config {
    /// Reads settings for `game` from the `text` of a settings file.
    ///
    /// The sections for all games are applied first and the game's own on top, wherever in the
    /// file they stand. A line that is not understood is skipped, so that a typing mistake costs
    /// one setting and not the whole file.
    fn parse(text: &str, game: &Game) -> Self {
        let mut config = Self::default();

        for own in [false, true] {
            let mut section = None;

            for line in text.lines() {
                // No value the settings take contains a `#`, so what follows one is a comment.
                let line = line.split('#').next().unwrap_or_default().trim();

                if let Some(header) = line
                    .strip_prefix('[')
                    .and_then(|rest| rest.strip_suffix(']'))
                    && !header.contains('"')
                {
                    section = game.section(header.trim(), own);
                } else if let Some((section, (key, value))) = section.zip(line.split_once('=')) {
                    config.set(section, key.trim(), value.trim());
                }
            }
        }

        config
    }

    /// Applies one key of a section. An unknown key or a bad value changes nothing.
    fn set(&mut self, section: &str, key: &str, value: &str) {
        let text = value.trim_matches('"');

        match (section, key) {
            (OVERLAY_SECTION, "enabled") => {
                if let Ok(enabled) = text.parse() {
                    self.overlay = enabled;
                }
            }
            (OVERLAY_SECTION, "preset") => {
                self.preset = match text {
                    "minimal" => Preset::Minimal,
                    "compact" => Preset::Compact,
                    "standard" => Preset::Standard,
                    _ => self.preset,
                };
            }
            (OVERLAY_SECTION, "metrics") => {
                if let Some(metrics) = Metrics::parse(value) {
                    self.metrics = metrics;
                }
            }
            (OVERLAY_SECTION, "opacity") => {
                if let Ok(opacity) = text.parse::<f32>()
                    && opacity.is_finite()
                {
                    self.opacity = opacity.clamp(0.0, 1.0);
                }
            }
            (OVERLAY_SECTION, "position") => {
                if let Some((horizontal, vertical)) = position(text) {
                    self.horizontal = horizontal;
                    self.vertical = vertical;
                }
            }
            (LIMITER_SECTION, "fps") => {
                if let Ok(frame_limit) = text.parse() {
                    self.frame_limit = frame_limit;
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

/// The extension of a Windows program, which marks the game's name on a Wine command line.
const WINDOWS_EXTENSION: &[u8] = b".exe";

/// The game the layer is loaded into, by the names a settings file may call it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Game {
    /// The Steam app ID, which Steam puts in the environment of the games it starts.
    steam_app: Option<String>,
    /// The name of the Windows program, for a game that runs through Wine or Proton.
    windows_program: Option<String>,
    /// The file name of the executable, without its extension. For a game that runs through
    /// Wine this is Wine's own loader, the same for every game.
    executable: Option<String>,
}

impl Game {
    /// Identifies the running process.
    fn current() -> Self {
        let steam_app = ["SteamAppId", "SteamGameId"]
            .into_iter()
            .find_map(|variable| env::var(variable).ok())
            .filter(|id| !id.is_empty());
        let executable = env::current_exe().ok().and_then(|path| {
            let name = path.file_stem()?.to_str()?;
            Some(name.to_owned())
        });
        // Wine replaces the command line of its processes with the Windows one.
        let windows_program = fs::read("/proc/self/cmdline")
            .ok()
            .and_then(|command_line| windows_program(&command_line));

        Self {
            steam_app,
            windows_program,
            executable,
        }
    }

    /// Returns every name a settings file may call this game, most specific first.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        [&self.steam_app, &self.windows_program, &self.executable]
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    /// Returns the settings section that the header `name` stands for, if it is in force.
    ///
    /// With `own` unset that is a section for all games, such as `overlay`. With `own` set it is
    /// a section for this game, such as `game.252950.overlay`, of which `overlay` is returned.
    fn section<'a>(&self, name: &'a str, own: bool) -> Option<&'a str> {
        let Some(scoped) = name.strip_prefix(GAME_PREFIX) else {
            return (!own).then_some(name);
        };
        let (game, section) = scoped.rsplit_once('.')?;
        let is_this_game = self.names().any(|known| known == game);

        (own && is_this_game).then_some(section)
    }
}

/// Returns the name of the Windows program in a process command line, without its extension:
/// `RocketLeague` for `Z:\\games\\Binaries\\Win64\\RocketLeague.exe -nomovie`.
///
/// Returns `None` if the command line names no Windows program, which is the case for every
/// native game.
fn windows_program(command_line: &[u8]) -> Option<String> {
    let extension_at = command_line
        .windows(WINDOWS_EXTENSION.len())
        .position(|window| window.eq_ignore_ascii_case(WINDOWS_EXTENSION))?;
    let path = command_line.get(..extension_at)?;
    // The name starts after the last separator of either system, or after the end of an earlier
    // argument, which the kernel marks with a zero byte.
    let name_at = path
        .iter()
        .rposition(|byte| matches!(byte, b'/' | b'\\' | b'"' | 0))
        .map_or(0, |separator| separator + 1);
    let name = core::str::from_utf8(path.get(name_at..)?).ok()?;

    (!name.is_empty()).then(|| name.to_owned())
}

/// Where the settings of this process come from.
#[derive(Clone, Debug)]
pub(crate) struct Source {
    file: Option<PathBuf>,
    /// The file whose existence hides the HUD. See `paths::hidden_marker`.
    hidden_marker: Option<PathBuf>,
    game: Game,
}

/// What the settings looked like on disk at one moment. Two stamps that differ mean the settings
/// are worth loading again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    /// When the settings file was last written, if it exists.
    modified: Option<SystemTime>,
    /// Whether the marker that hides the HUD exists.
    hidden: bool,
}

impl Source {
    /// Returns the settings source of the running process.
    pub(crate) fn current() -> Self {
        Self {
            file: paths::settings_file(),
            hidden_marker: paths::hidden_marker(),
            game: Game::current(),
        }
    }

    /// Returns the names a settings file may call the running game, most specific first.
    pub(crate) fn game_names(&self) -> impl Iterator<Item = &str> {
        self.game.names()
    }

    /// Returns the state of the settings on disk, which costs two `stat` calls and no read.
    pub(crate) fn stamp(&self) -> Stamp {
        let modified = self
            .file
            .as_ref()
            .and_then(|file| fs::metadata(file).ok()?.modified().ok());

        Stamp {
            modified,
            hidden: self.is_hidden(),
        }
    }

    fn is_hidden(&self) -> bool {
        self.hidden_marker
            .as_ref()
            .is_some_and(|marker| marker.exists())
    }

    /// Reads the settings file, the marker and the environment. A missing file means default
    /// settings.
    ///
    /// Performs file I/O, so it must stay off the presentation path.
    pub(crate) fn load(&self) -> Config {
        let mut config = self
            .file
            .as_ref()
            .and_then(|file| fs::read_to_string(file).ok())
            .map_or_else(Config::default, |text| Config::parse(&text, &self.game));

        // Two switches outside the file turn the HUD off: the environment, for one launch, and
        // the marker that `frametrace toggle` flips, for a hotkey.
        let off_by_environment =
            env::var_os(OVERLAY_VARIABLE).is_some_and(|value| value == OVERLAY_OFF);
        if off_by_environment || self.is_hidden() {
            config.overlay = false;
        }
        config
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rocket_league() -> Game {
        Game {
            steam_app: Some("252950".into()),
            windows_program: Some("RocketLeague".into()),
            executable: Some("wine64-preloader".into()),
        }
    }

    #[test]
    fn given_a_settings_file_when_parsed_then_every_section_is_applied() {
        let text = r#"
            # Where the HUD goes.
            [overlay]
            preset   = "compact"
            position = "bottom-right"   # away from the boost meter
            opacity  = 0.5
            metrics  = ["fps", "lows", "gpu", "warp-drive"]

            [limiter]
            fps = 480

            [hotkeys]
            enabled = false
        "#;

        let config = Config::parse(text, &Game::default());

        assert_eq!(
            config,
            Config {
                overlay: true,
                preset: Preset::Compact,
                metrics: Metrics::FPS.union(Metrics::LOWS).union(Metrics::GPU),
                horizontal: Anchor::End,
                vertical: Anchor::End,
                opacity: 0.5,
                frame_limit: 480,
            }
        );
    }

    #[test]
    fn given_a_profile_for_this_game_when_parsed_then_it_wins_over_the_general_settings() {
        // The profile stands first, to show that the order in the file does not matter.
        let text = "[game.252950.limiter]\nfps = 240\n\
                    [game.vkcube.limiter]\nfps = 30\n\
                    [limiter]\nfps = 480\n\
                    [overlay]\npreset = \"minimal\"\n";

        let in_rocket_league = Config::parse(text, &rocket_league());
        let elsewhere = Config::parse(text, &Game::default());

        assert_eq!(in_rocket_league.frame_limit, 240);
        assert_eq!(
            in_rocket_league.preset,
            Preset::Minimal,
            "general settings still apply"
        );
        assert_eq!(elsewhere.frame_limit, 480);
    }

    #[test]
    fn given_a_wine_command_line_when_read_then_the_windows_program_names_the_game() {
        let proton = b"Z:\\games\\rocketleague\\Binaries\\Win64\\RocketLeague.exe\0-nomovie\0";
        let joined = b"wine64\0C:\\Program Files\\Epic Games\\Game\\Launcher.EXE -fullscreen\0";

        assert_eq!(windows_program(proton).as_deref(), Some("RocketLeague"));
        assert_eq!(windows_program(joined).as_deref(), Some("Launcher"));
        assert_eq!(windows_program(b"/usr/bin/vkcube\0--present_mode\0"), None);
    }

    #[test]
    fn given_a_game_under_wine_when_parsed_then_a_profile_by_its_windows_name_applies() {
        let text =
            "[game.RocketLeague.limiter]\nfps = 480\n[game.wine64-preloader.limiter]\nfps = 30\n";
        let epic_build = Game {
            steam_app: None,
            ..rocket_league()
        };

        // Both names match, and the file's later section wins, as for any repeated key.
        assert_eq!(Config::parse(text, &epic_build).frame_limit, 30);
        assert_eq!(Config::parse(text, &Game::default()).frame_limit, 0);
    }

    #[test]
    fn given_values_that_make_no_sense_when_parsed_then_the_defaults_stay() {
        let text = "[overlay]\nposition = \"upstairs\"\nopacity = lots\npreset = huge\n\
                    enabled = maybe\nmetrics = everything\n[limiter]\nfps = fast\n";

        assert_eq!(Config::parse(text, &Game::default()), Config::default());
    }
}
