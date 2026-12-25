// SPDX-License-Identifier: MIT

//! The layout of the HUD panel.
//!
//! Every size, position and colour here is taken from the HUD design, which is specified in CSS
//! pixels at a scale of one. The layout follows the CSS box model closely enough that text lands
//! on the same pixel rows as in the design: rows are as tall as their tallest line, and lines sit
//! on the baseline the font metrics give.
//!
//! Coordinates are relative to the top left corner of the panel. The shader moves the panel to
//! its place on screen.

use core::{
    fmt::{
        self,
        Write, //
    },
    time::Duration,
};

use super::{
    font::Face,
    font_data::{
        GEIST_400_10,
        GEIST_400_11,
        GEIST_500_10,
        GEIST_600_10,
        MONO_400_10,
        MONO_400_11,
        MONO_400_12,
        MONO_400_13,
        MONO_400_15,
        MONO_500_40, //
    },
    geometry::{
        Color,
        Geometry, //
    },
};
use crate::metrics::{
    SPIKE_FACTOR,
    Snapshot,
    Timeline, //
};

/// Width of the panel, border included.
const PANEL_WIDTH: f32 = 296.0;
/// Space between the panel's left or right edge and its content.
const PADDING_X: f32 = 16.0;
/// Space between the panel's top or bottom edge and its content.
const PADDING_Y: f32 = 14.0;
/// Radius of the panel's corners.
const CORNER_RADIUS: f32 = 8.0;
/// Width of the panel's border and of the rules between sections.
const HAIRLINE: f32 = 1.0;
/// Vertical space between two sections.
const SECTION_GAP: f32 = 12.0;
/// Width of the content area.
const CONTENT_WIDTH: f32 = PANEL_WIDTH - 2.0 * PADDING_X;

/// Primary text.
const TEXT: Color = Color::rgb(0xED, 0xEF, 0xF2);
/// Secondary text, for labels next to a primary value.
const MUTED: Color = Color::rgb(0xA1, 0xA8, 0xB1);
/// Tertiary text, for captions and units.
const DIM: Color = Color::rgb(0x7C, 0x84, 0x8E);
/// The one colour that means something is wrong.
const ALERT: Color = Color::rgb(0xFF, 0x8A, 0x3D);
/// The panel background, before the user's opacity is applied.
const PANEL_FILL: Color = Color::rgb(12, 14, 16);
/// The panel border.
const PANEL_BORDER: Color = Color::rgb(255, 255, 255).with_opacity(0.08);
/// The rule above a section.
const RULE: Color = Color::rgb(255, 255, 255).with_opacity(0.07);
/// The bottom edge of the graph.
const GRAPH_AXIS: Color = Color::rgb(255, 255, 255).with_opacity(0.10);
/// The frame-time curve.
const GRAPH_CURVE: Color = TEXT.with_opacity(0.9);

/// Letter spacing of the product name: 0.16 em at 10 px.
const NAME_SPACING: f32 = 1.6;
/// Letter spacing of the frame rate: -0.04 em at 40 px.
const RATE_SPACING: f32 = -1.6;
/// Letter spacing of the frame rate's unit: 0.08 em at 10 px.
const UNIT_SPACING: f32 = 0.8;
/// Line height of the frame rate, which the design sets to the font size.
const RATE_LINE_HEIGHT: f32 = 40.0;
/// Space between the frame rate and its unit.
const RATE_GAP: f32 = 6.0;

/// Height of the frame-time graph.
const GRAPH_HEIGHT: f32 = 40.0;
/// Horizontal distance between two points of the curve.
const GRAPH_STEP: f32 = 2.0;
/// How far above the graph's bottom edge the typical frame time sits.
///
/// The design draws a 2.08 ms frame time at y = 25.4 of 40. Scaling the curve to the typical
/// frame time keeps that proportion at every frame rate, and puts the spike threshold, at twice
/// the typical frame time, a little under the top edge.
const GRAPH_TYPICAL_HEIGHT: f32 = 14.6;
/// The curve never comes closer than this to the top edge, so a clipped spike stays visible.
const GRAPH_TOP_INSET: f32 = 1.0;
/// Thickness of the curve and of the spike markers.
const GRAPH_STROKE: f32 = 1.25;
/// Length of one dash of the spike threshold line.
const DASH_LENGTH: f32 = 1.0;
/// Distance from the start of one dash to the start of the next.
const DASH_PERIOD: f32 = 4.0;

/// Number of figures in the row below the graph.
const FIGURE_COUNT: usize = 3;
/// Horizontal space between two figures.
const FIGURE_GAP: f32 = 8.0;
/// Vertical space between a figure's caption and its value.
const CAPTION_GAP: f32 = 3.0;

/// Space between a section's rule and its content.
const RULE_PADDING: f32 = 12.0;
/// Diameter of the dot that marks a spike.
const SPIKE_DOT: f32 = 6.0;
/// Distance from the baseline up to the centre of the spike dot: half the height of a digit.
const SPIKE_DOT_RISE: f32 = 4.0;
/// Width reserved for the spike dot, and the space after it.
const SPIKE_DOT_COLUMN: f32 = 18.0;
/// A spike older than this is no longer shown.
const SPIKE_DISPLAY: Duration = Duration::from_secs(30);

/// Milliseconds in a second, for display.
const MILLIS_PER_SEC: f32 = 1000.0;

/// What the HUD shows.
pub(super) struct Content<'a> {
    /// The pacing figures, once enough frames have been seen.
    pub(super) snapshot: Option<Snapshot>,
    /// The last two seconds of frame times.
    pub(super) timeline: &'a Timeline,
    /// The latest spike: how long the frame took and how long ago it was.
    pub(super) spike: Option<(Duration, Duration)>,
    /// Width and height of the swapchain in pixels.
    pub(super) resolution: [u32; 2],
    /// Name of the swapchain's present mode.
    pub(super) present_mode: &'a str,
    /// Name and version of the engine or translation layer that drives Vulkan.
    pub(super) engine: &'a str,
    /// Opacity of the panel background, from 0.0 to 1.0.
    pub(super) opacity: f32,
}

/// Replaces `geometry` with the HUD panel for `content` and returns the panel's size.
pub(super) fn build(geometry: &mut Geometry, content: &Content<'_>) -> [f32; 2] {
    geometry.clear();
    // The panel is drawn first and sized last, once the sections have been laid out below it.
    geometry.rounded(
        [0.0; 4],
        CORNER_RADIUS,
        PANEL_FILL.with_opacity(content.opacity),
        HAIRLINE,
        PANEL_BORDER,
    );

    let mut y = PADDING_Y;
    y = header(geometry, y, content) + SECTION_GAP;
    y = rate(geometry, y, content.snapshot) + SECTION_GAP;
    y = graph(geometry, y, content) + SECTION_GAP;
    y = figures(geometry, y, content.snapshot) + SECTION_GAP;
    y = spike(geometry, y, content.spike) + SECTION_GAP;
    y = footer(geometry, y, content);

    let size = [PANEL_WIDTH, y + PADDING_Y];
    geometry.resize_first([0.0, 0.0, size[0], size[1]]);
    size
}

/// The product name and the resolution. Returns the bottom edge of the section.
fn header(geometry: &mut Geometry, top: f32, content: &Content<'_>) -> f32 {
    let [width, height] = content.resolution;
    let resolution = label(format_args!("{width}\u{d7}{height}"));
    let line = GEIST_600_10.line_height().max(MONO_400_10.line_height());

    geometry.text(
        &GEIST_600_10,
        "FRAMETRACE",
        PADDING_X,
        top + centered_baseline(&GEIST_600_10, line),
        NAME_SPACING,
        MUTED,
    );
    right_aligned(
        geometry,
        &MONO_400_10,
        resolution.as_str(),
        top + centered_baseline(&MONO_400_10, line),
        DIM,
    );

    top + line
}

/// The frame rate and the frame time. Returns the bottom edge of the section.
fn rate(geometry: &mut Geometry, top: f32, snapshot: Option<Snapshot>) -> f32 {
    // The three texts share a baseline, and the frame rate's line box is the tallest.
    let baseline = top + MONO_500_40.baseline_in(RATE_LINE_HEIGHT);

    if let Some(snapshot) = snapshot {
        let frame_time = snapshot.frame_time.as_secs_f32();
        let frames_per_second = label(format_args!("{:.0}", frame_time.recip()));
        let milliseconds = label(format_args!("{:.2}", frame_time * MILLIS_PER_SEC));

        let pen = geometry.text(
            &MONO_500_40,
            frames_per_second.as_str(),
            PADDING_X,
            baseline,
            RATE_SPACING,
            TEXT,
        );
        geometry.text(
            &GEIST_500_10,
            "FPS",
            pen + RATE_GAP,
            baseline,
            UNIT_SPACING,
            MUTED,
        );

        let unit = " ms";
        let unit_width = MONO_400_11.width(unit, 0.0);
        let value_width = MONO_400_15.width(milliseconds.as_str(), 0.0);
        let x = PANEL_WIDTH - PADDING_X - unit_width - value_width;
        let pen = geometry.text(&MONO_400_15, milliseconds.as_str(), x, baseline, 0.0, TEXT);
        geometry.text(&MONO_400_11, unit, pen, baseline, 0.0, DIM);
    }

    top + RATE_LINE_HEIGHT
}

/// The frame-time graph. Returns the bottom edge of the section.
fn graph(geometry: &mut Geometry, top: f32, content: &Content<'_>) -> f32 {
    let left = PADDING_X;
    let bottom = top + GRAPH_HEIGHT;

    // The spike threshold, as a dotted line on a whole pixel row. The curve runs below it while
    // frames are steady, and whatever crosses it gets a marker.
    let threshold_row = (bottom - SPIKE_FACTOR as f32 * GRAPH_TYPICAL_HEIGHT).floor();
    let mut dash = 0.0;
    while dash < CONTENT_WIDTH {
        geometry.solid([left + dash, threshold_row, DASH_LENGTH, HAIRLINE], DIM);
        dash += DASH_PERIOD;
    }
    geometry.solid(
        [left, bottom - HAIRLINE, CONTENT_WIDTH, HAIRLINE],
        GRAPH_AXIS,
    );

    let Some(typical) = content.snapshot.map(|snapshot| snapshot.typical) else {
        return bottom;
    };
    let typical = typical.as_secs_f32();
    if typical <= 0.0 {
        return bottom;
    }
    let height_of = |frame_time: Duration| {
        let relative = frame_time.as_secs_f32() / typical;
        (bottom - relative * GRAPH_TYPICAL_HEIGHT).clamp(top + GRAPH_TOP_INSET, bottom)
    };

    let mut previous: Option<[f32; 2]> = None;
    for (column, frame_time) in content.timeline.columns().enumerate() {
        // CAST: `column` is below the timeline's column count, far within `f32` precision.
        let point = [left + column as f32 * GRAPH_STEP, height_of(frame_time)];
        if let Some(previous) = previous {
            geometry.line(previous, point, GRAPH_STROKE, GRAPH_CURVE);
        }
        previous = Some(point);
    }

    // Spike markers go on top of the curve. A spike longer than one slice fills several in a
    // row, and gets one marker, where it starts.
    let mut in_spike = false;
    for (column, frame_time) in content.timeline.columns().enumerate() {
        let is_spike = frame_time.as_secs_f32() > typical * SPIKE_FACTOR as f32;
        if is_spike && !in_spike {
            // CAST: As above.
            let x = left + column as f32 * GRAPH_STEP;
            geometry.smooth(
                [x - GRAPH_STROKE / 2.0, top, GRAPH_STROKE, GRAPH_HEIGHT],
                ALERT,
            );
        }
        in_spike = is_spike;
    }

    bottom
}

/// The 1 % low, the 0.1 % low and the 99th percentile. Returns the bottom edge of the section.
fn figures(geometry: &mut Geometry, top: f32, snapshot: Option<Snapshot>) -> f32 {
    let caption_line = GEIST_400_10.line_height();
    let value_line = MONO_400_13.line_height();
    let caption_baseline = top + GEIST_400_10.baseline_in(caption_line);
    let value_baseline = top + caption_line + CAPTION_GAP + MONO_400_13.baseline_in(value_line);

    // CAST: `FIGURE_COUNT` is a small constant.
    let gaps = FIGURE_GAP * (FIGURE_COUNT - 1) as f32;
    let column_width = (CONTENT_WIDTH - gaps) / FIGURE_COUNT as f32;

    let values = snapshot.map(|snapshot| {
        [
            label(format_args!("{:.0}", snapshot.p99.as_secs_f32().recip())),
            label(format_args!("{:.0}", snapshot.p99_9.as_secs_f32().recip())),
            label(format_args!(
                "{:.2} ms",
                snapshot.p99.as_secs_f32() * MILLIS_PER_SEC
            )),
        ]
    });

    for (column, caption) in ["1% low", "0.1% low", "P99"].into_iter().enumerate() {
        // CAST: `column` is below `FIGURE_COUNT`.
        let x = PADDING_X + column as f32 * (column_width + FIGURE_GAP);
        geometry.text(&GEIST_400_10, caption, x, caption_baseline, 0.0, DIM);
        if let Some(value) = values.as_ref().and_then(|values| values.get(column)) {
            geometry.text(&MONO_400_13, value.as_str(), x, value_baseline, 0.0, TEXT);
        }
    }

    top + caption_line + CAPTION_GAP + value_line
}

/// The latest spike. Returns the bottom edge of the section.
fn spike(geometry: &mut Geometry, top: f32, spike: Option<(Duration, Duration)>) -> f32 {
    geometry.solid([PADDING_X, top, CONTENT_WIDTH, HAIRLINE], RULE);

    // The texts share a baseline, and the frame time's line box is the tallest.
    let row_top = top + HAIRLINE + RULE_PADDING;
    let line = MONO_400_12.line_height();
    let baseline = row_top + MONO_400_12.baseline_in(line);

    match spike.filter(|&(_, age)| age < SPIKE_DISPLAY) {
        Some((duration, age)) => {
            let duration = label(format_args!(
                "{:.1} ms",
                duration.as_secs_f32() * MILLIS_PER_SEC
            ));
            let age = label(format_args!("{:.1} s ago", age.as_secs_f32()));

            geometry.rounded(
                [
                    PADDING_X,
                    baseline.round() - SPIKE_DOT_RISE - SPIKE_DOT / 2.0,
                    SPIKE_DOT,
                    SPIKE_DOT,
                ],
                SPIKE_DOT / 2.0,
                ALERT,
                0.0,
                Color::TRANSPARENT,
            );
            geometry.text(
                &MONO_400_12,
                duration.as_str(),
                PADDING_X + SPIKE_DOT_COLUMN,
                baseline,
                0.0,
                TEXT,
            );
            right_aligned(geometry, &MONO_400_10, age.as_str(), baseline, DIM);
        }
        None => {
            geometry.text(
                &GEIST_400_11,
                "No recent spikes",
                PADDING_X,
                baseline,
                0.0,
                DIM,
            );
        }
    }

    row_top + line
}

/// The present mode and the engine. Returns the bottom edge of the section.
fn footer(geometry: &mut Geometry, top: f32, content: &Content<'_>) -> f32 {
    let line = MONO_400_10.line_height();
    let baseline = top + MONO_400_10.baseline_in(line);

    geometry.text(
        &MONO_400_10,
        content.present_mode,
        PADDING_X,
        baseline,
        0.0,
        DIM,
    );
    right_aligned(geometry, &MONO_400_10, content.engine, baseline, DIM);

    top + line
}

/// Adds `text` so that it ends at the right edge of the content area.
fn right_aligned(geometry: &mut Geometry, face: &Face, text: &str, baseline: f32, color: Color) {
    let x = PANEL_WIDTH - PADDING_X - face.width(text, 0.0);
    geometry.text(face, text, x, baseline, 0.0, color);
}

/// Returns the offset of a face's baseline when its line is centred in a row of `row_height`.
fn centered_baseline(face: &Face, row_height: f32) -> f32 {
    let line = face.line_height();
    (row_height - line) / 2.0 + face.baseline_in(line)
}

/// The longest text a [`Label`] holds, in bytes.
const LABEL_CAPACITY: usize = 24;

/// A short formatted string that lives on the stack.
///
/// The HUD formats numbers on the presentation path, where `format!` would allocate.
///
/// # Invariants
///
/// The first `len` bytes of `bytes` are valid UTF-8, and `len` is at most [`LABEL_CAPACITY`].
struct Label {
    bytes: [u8; LABEL_CAPACITY],
    len: usize,
}

impl Label {
    fn as_str(&self) -> &str {
        // The invariant makes the fallbacks unreachable, and they keep this free of a panic.
        let written = self.bytes.get(..self.len).unwrap_or_default();
        core::str::from_utf8(written).unwrap_or_default()
    }
}

impl Write for Label {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let free = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;

        // INVARIANT: A whole `str` is appended, so the content stays valid UTF-8, and `end` is
        // within the buffer because the slice above exists.
        free.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// Formats `arguments` into a [`Label`]. Text beyond the capacity is cut off.
fn label(arguments: fmt::Arguments<'_>) -> Label {
    // INVARIANT: An empty label holds zero bytes.
    let mut label = Label {
        bytes: [0; LABEL_CAPACITY],
        len: 0,
    };
    // An error means the text did not fit. What fit is still worth showing.
    let _ = label.write_fmt(arguments);
    label
}

#[cfg(test)]
mod tests {
    use std::{
        hint::black_box,
        time::Instant, //
    };

    use super::{
        super::geometry::Kind,
        *, //
    };

    /// The height of the panel in the design, with every section shown.
    const DESIGN_HEIGHT: f32 = 256.0;

    #[test]
    fn given_a_running_game_when_built_then_the_panel_has_the_designs_size_and_holds_everything() {
        let mut timeline = Timeline::new();
        let mut now = Instant::now();
        for _ in 0..2000 {
            now += Duration::from_millis(2);
            timeline.record(now, Duration::from_millis(2));
        }
        let content = Content {
            snapshot: Some(Snapshot {
                frame_time: Duration::from_micros(2053),
                typical: Duration::from_millis(2),
                p99: Duration::from_micros(2930),
                p99_9: Duration::from_micros(3500),
            }),
            timeline: &timeline,
            spike: Some((Duration::from_micros(23_400), Duration::from_millis(800))),
            resolution: [2560, 1440],
            present_mode: "Immediate",
            engine: "DXVK 2.7",
            opacity: 0.86,
        };
        let mut geometry = Geometry::new();

        let size = build(&mut geometry, &content);

        assert_eq!(size, [PANEL_WIDTH, DESIGN_HEIGHT]);
        assert_eq!(
            geometry.quads().first().map(|panel| panel.rect),
            Some([0.0, 0.0, PANEL_WIDTH, DESIGN_HEIGHT])
        );
        for quad in geometry.quads() {
            let [x, y, third, fourth] = quad.rect;
            let (right, bottom) = if quad.kind == Kind::Line as u32 {
                (third, fourth)
            } else {
                (x + third, y + fourth)
            };
            assert!(x >= 0.0 && y >= 0.0, "{quad:?} starts outside the panel");
            assert!(
                right <= PANEL_WIDTH && bottom <= DESIGN_HEIGHT,
                "{quad:?} ends outside the panel"
            );
        }
    }

    #[test]
    fn given_text_longer_than_a_label_when_formatted_then_what_fits_is_kept() {
        // Each number is written in one piece: the first fits, the second does not. The black
        // box keeps the compiler from folding both into one string literal.
        let (fits, overflows) = (black_box(1_234_567_890_u64), black_box(u64::MAX));
        let long = label(format_args!("{fits}{overflows}"));

        assert_eq!(long.as_str(), "1234567890");
    }
}
