// SPDX-License-Identifier: MIT

//! The shapes a HUD frame is made of, in the form the vertex shader reads.

use super::{
    font::Face,
    font_data::{
        ATLAS_HEIGHT,
        ATLAS_WIDTH, //
    },
};

/// The most shapes one HUD frame may hold. The full HUD needs under half of this.
///
/// It sizes the vertex buffers, so raising it costs memory in every game.
pub(super) const MAX_QUADS: usize = 1024;

/// A colour as the HUD design gives it: sRGB with straight alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Color(pub(super) [u8; 4]);

impl Color {
    /// The alpha of an opaque colour.
    const OPAQUE: u8 = u8::MAX;

    /// Creates an opaque colour from its red, green and blue parts.
    pub(super) const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self([red, green, blue, Self::OPAQUE])
    }

    /// Returns this colour with `opacity`, from 0.0 for transparent to 1.0 for opaque.
    pub(super) const fn with_opacity(self, opacity: f32) -> Self {
        let [red, green, blue, _] = self.0;
        // Adding a half rounds to the nearest step.
        let alpha = opacity.clamp(0.0, 1.0) * Self::OPAQUE as f32 + 0.5;

        // CAST: `alpha` is between 0.5 and 255.5, and the cast drops the fraction.
        Self([red, green, blue, alpha as u8])
    }

    /// A colour that draws nothing.
    pub(super) const TRANSPARENT: Self = Self([0; 4]);
}

/// What a [`Quad`] draws. The values match the `KIND_*` constants in the shaders.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// An axis-aligned rectangle on whole pixels, filled with one colour.
    Solid = 0,
    /// A glyph: the fill colour, masked by a region of the atlas.
    Glyph = 1,
    /// An anti-aliased rectangle with optional rounded corners and an inner border.
    Box = 2,
    /// A line segment from left to right, anti-aliased, with flat ends.
    Line = 3,
}

/// One shape, drawn as one instance of a four-vertex strip.
///
/// The layout is the vertex input layout of the pipeline, so the field order, types and sizes
/// here are fixed by `overlay::pipeline`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct Quad {
    /// Left, top, width and height in pixels. For [`Kind::Line`], the two end points.
    pub(super) rect: [f32; 4],
    /// Depends on the kind: atlas coordinates for a glyph, corner radius and border width for a
    /// box, thickness for a line.
    pub(super) params: [f32; 4],
    /// The colour of the shape.
    pub(super) fill: [u8; 4],
    /// The colour of a box's border.
    pub(super) border: [u8; 4],
    /// The [`Kind`], as the shader reads it.
    pub(super) kind: u32,
}

/// The shapes of one HUD frame.
///
/// The storage is allocated once. Shapes beyond [`MAX_QUADS`] are dropped, so building a frame
/// never allocates.
pub(super) struct Geometry {
    quads: Vec<Quad>,
}

impl Geometry {
    /// Creates empty geometry with room for [`MAX_QUADS`] shapes.
    pub(super) fn new() -> Self {
        Self {
            quads: Vec::with_capacity(MAX_QUADS),
        }
    }

    /// Removes every shape.
    pub(super) fn clear(&mut self) {
        self.quads.clear();
    }

    /// Returns the shapes, in drawing order.
    pub(super) fn quads(&self) -> &[Quad] {
        &self.quads
    }

    /// Replaces the rectangle of the first shape, if there is one.
    ///
    /// A backdrop has to be added before its content to be drawn under it, at which point the
    /// size of the content is not known yet.
    pub(super) fn resize_first(&mut self, rect: [f32; 4]) {
        if let Some(first) = self.quads.first_mut() {
            first.rect = rect;
        }
    }

    fn push(&mut self, quad: Quad) {
        if self.quads.len() < MAX_QUADS {
            self.quads.push(quad);
        }
    }

    /// Adds a rectangle on whole pixels.
    pub(super) fn solid(&mut self, rect: [f32; 4], color: Color) {
        self.push(Quad {
            rect,
            params: [0.0; 4],
            fill: color.0,
            border: Color::TRANSPARENT.0,
            kind: Kind::Solid as u32,
        });
    }

    /// Adds an anti-aliased rectangle, which may sit between pixels.
    pub(super) fn smooth(&mut self, rect: [f32; 4], color: Color) {
        self.rounded(rect, 0.0, color, 0.0, Color::TRANSPARENT);
    }

    /// Adds a rectangle with corners of `radius` and a border drawn inside its edge.
    pub(super) fn rounded(
        &mut self,
        rect: [f32; 4],
        radius: f32,
        fill: Color,
        border_width: f32,
        border: Color,
    ) {
        self.push(Quad {
            rect,
            params: [radius, border_width, 0.0, 0.0],
            fill: fill.0,
            border: border.0,
            kind: Kind::Box as u32,
        });
    }

    /// Adds a line from `from` to `to`, which must lie to the right of `from`.
    pub(super) fn line(&mut self, from: [f32; 2], to: [f32; 2], thickness: f32, color: Color) {
        self.push(Quad {
            rect: [from[0], from[1], to[0], to[1]],
            params: [thickness, 0.0, 0.0, 0.0],
            fill: color.0,
            border: Color::TRANSPARENT.0,
            kind: Kind::Line as u32,
        });
    }

    /// Adds `text` with its left edge at `x` and its baseline at `baseline`.
    ///
    /// Each glyph is placed on whole pixels, which keeps the pre-rendered bitmaps sharp. Returns
    /// the pen position after the last character.
    pub(super) fn text(
        &mut self,
        face: &Face,
        text: &str,
        x: f32,
        baseline: f32,
        letter_spacing: f32,
        color: Color,
    ) -> f32 {
        let baseline = baseline.round();
        let mut pen = x;

        for character in text.chars() {
            let glyph = face.glyph(character);
            if glyph.width > 0 {
                let (width, height) = (f32::from(glyph.width), f32::from(glyph.height));
                let (atlas_x, atlas_y) = (f32::from(glyph.x), f32::from(glyph.y));

                self.push(Quad {
                    rect: [
                        pen.round() + f32::from(glyph.left),
                        baseline - f32::from(glyph.top),
                        width,
                        height,
                    ],
                    params: [
                        atlas_x / ATLAS_WIDTH as f32,
                        atlas_y / ATLAS_HEIGHT as f32,
                        (atlas_x + width) / ATLAS_WIDTH as f32,
                        (atlas_y + height) / ATLAS_HEIGHT as f32,
                    ],
                    fill: color.0,
                    border: Color::TRANSPARENT.0,
                    kind: Kind::Glyph as u32,
                });
            }
            pen += glyph.advance + letter_spacing;
        }

        pen
    }
}
