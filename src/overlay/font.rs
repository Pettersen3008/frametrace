// SPDX-License-Identifier: MIT

//! Text metrics: where each glyph of a string goes.
//!
//! The glyphs themselves are pre-rendered into the atlas by `tools/bake_atlas.py`. One [`Face`]
//! exists per combination of family, weight and pixel size the HUD uses.

/// Number of glyphs in a face: printable ASCII followed by [`EXTRA_CHARACTERS`].
pub(super) const GLYPH_COUNT: usize = ASCII_COUNT + EXTRA_CHARACTERS.len();

/// The first printable ASCII character, which sits in slot zero of a face.
const FIRST_ASCII: char = ' ';
/// The last printable ASCII character.
const LAST_ASCII: char = '~';
/// Number of printable ASCII characters.
const ASCII_COUNT: usize = LAST_ASCII as usize - FIRST_ASCII as usize + 1;

/// The characters beyond ASCII that HUD strings use, in the order the atlas stores them.
///
/// Keep this in step with `EXTRAS` in `tools/bake_atlas.py`.
const EXTRA_CHARACTERS: [char; 3] = ['\u{b7}', '\u{d7}', '\u{b0}'];

/// What an unknown character is drawn as.
const FALLBACK: char = '?';

/// One pre-rendered glyph.
pub(super) struct Glyph {
    /// How far the pen moves after the glyph, in pixels.
    pub(super) advance: f32,
    /// Horizontal distance from the pen to the left edge of the bitmap.
    pub(super) left: i8,
    /// Vertical distance from the baseline up to the top edge of the bitmap.
    pub(super) top: i8,
    /// Width of the bitmap in pixels. Zero for a glyph without ink, such as a space.
    pub(super) width: u8,
    /// Height of the bitmap in pixels.
    pub(super) height: u8,
    /// Left edge of the bitmap in the atlas.
    pub(super) x: u16,
    /// Top edge of the bitmap in the atlas.
    pub(super) y: u16,
}

impl Glyph {
    /// Creates a glyph. The argument order matches the generated tables.
    pub(super) const fn new(
        advance: f32,
        left: i8,
        top: i8,
        width: u8,
        height: u8,
        x: u16,
        y: u16,
    ) -> Self {
        Self {
            advance,
            left,
            top,
            width,
            height,
            x,
            y,
        }
    }
}

/// A font family at one weight and pixel size.
///
/// The vertical metrics are whole pixels, rounded the way browsers round them, so that a line of
/// text lands on the same pixel rows as in the HUD design.
pub(super) struct Face {
    /// Distance from the baseline up to the top of a line.
    pub(super) ascent: u8,
    /// Distance from the baseline down to the bottom of a line.
    pub(super) descent: u8,
    /// Extra space between two lines.
    pub(super) line_gap: u8,
    /// The glyphs, indexed as [`Face::glyph`] describes.
    pub(super) glyphs: [Glyph; GLYPH_COUNT],
}

impl Face {
    /// Returns the glyph for `character`, or the one for [`FALLBACK`] if the face has none.
    pub(super) fn glyph(&self, character: char) -> &Glyph {
        let slot = match character {
            FIRST_ASCII..=LAST_ASCII => character as usize - FIRST_ASCII as usize,
            _ => EXTRA_CHARACTERS
                .iter()
                .position(|&extra| extra == character)
                .map_or(FALLBACK as usize - FIRST_ASCII as usize, |extra| {
                    ASCII_COUNT + extra
                }),
        };

        &self.glyphs[slot]
    }

    /// Returns the height of a line of text that sets no line height of its own.
    pub(super) fn line_height(&self) -> f32 {
        f32::from(self.ascent) + f32::from(self.descent) + f32::from(self.line_gap)
    }

    /// Returns the distance from the top of a line that is `line_height` tall to its baseline.
    ///
    /// The space the line has beyond the font's own height is split evenly above and below.
    pub(super) fn baseline_in(&self, line_height: f32) -> f32 {
        let content = f32::from(self.ascent) + f32::from(self.descent);
        (line_height - content) / 2.0 + f32::from(self.ascent)
    }

    /// Returns the width of `text`, with `letter_spacing` added after every character.
    pub(super) fn width(&self, text: &str, letter_spacing: f32) -> f32 {
        text.chars()
            .map(|character| self.glyph(character).advance + letter_spacing)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::super::font_data::MONO_400_10;

    #[test]
    fn given_a_monospaced_face_when_measuring_then_every_character_has_the_same_width() {
        let digit = MONO_400_10.width("0", 0.0);

        assert!(digit > 0.0);
        assert_eq!(MONO_400_10.width("1440\u{d7}", 0.0), 5.0 * digit);
        assert_eq!(
            MONO_400_10.width("\u{2603}", 0.0),
            digit,
            "falls back to `?`"
        );
    }
}
