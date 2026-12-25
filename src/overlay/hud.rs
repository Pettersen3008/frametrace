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
        MONO_500_16,
        MONO_500_17,
        MONO_500_40, //
    },
    geometry::{
        Color,
        Geometry, //
    },
};
use crate::{
    config::{
        Metrics,
        Preset, //
    },
    metrics::{
        SPIKE_FACTOR,
        Snapshot,
        Timeline, //
    },
    telemetry::Reading,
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

/// Height of one hardware row: the taller of its caption and its value.
const HARDWARE_ROW_HEIGHT: f32 = 16.0;
/// Vertical space between two hardware rows.
const HARDWARE_ROW_GAP: f32 = 8.0;
/// Width reserved for a hardware row's caption.
const HARDWARE_CAPTION_WIDTH: f32 = 34.0;
/// Width reserved for a hardware row's value.
const HARDWARE_VALUE_WIDTH: f32 = 92.0;
/// Horizontal space between the parts of a hardware row.
const HARDWARE_GAP: f32 = 10.0;
/// Thickness of a load bar.
const BAR_HEIGHT: f32 = 2.0;
/// The unfilled part of a load bar.
const BAR_TRACK: Color = Color::rgb(255, 255, 255).with_opacity(0.10);

/// Radius of the corners of the Minimal and Compact presets.
const STRIP_RADIUS: f32 = 6.0;
/// Letter spacing of the frame rate in the Minimal preset: -0.02 em at 17 px.
const MINIMAL_RATE_SPACING: f32 = -0.34;
/// What a preset shows in place of a figure that is not known yet.
const UNKNOWN: &str = "--";

/// Milliseconds in a second, for display.
const MILLIS_PER_SEC: f32 = 1000.0;
/// Bytes in a gibibyte, which graphics memory is advertised in under the name gigabyte.
const BYTES_PER_GIB: f64 = (1_u64 << 30) as f64;

/// What the HUD shows.
pub(super) struct Content<'a> {
    /// Which layout to use.
    pub(super) preset: Preset,
    /// Which figures to show, of the ones the layout has room for.
    pub(super) metrics: Metrics,
    /// The latest hardware sample. Figures the system does not provide are left out.
    pub(super) hardware: Reading,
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

/// Replaces `geometry` with the HUD for `content` and returns the HUD's size.
pub(super) fn build(geometry: &mut Geometry, content: &Content<'_>) -> [f32; 2] {
    geometry.clear();

    match content.preset {
        Preset::Minimal => minimal(geometry, content),
        Preset::Compact => compact(geometry, content),
        Preset::Standard => standard(geometry, content),
    }
}

/// The full panel. Returns its size.
fn standard(geometry: &mut Geometry, content: &Content<'_>) -> [f32; 2] {
    // The panel is drawn first and sized last, once the sections have been laid out below it.
    geometry.rounded(
        [0.0; 4],
        CORNER_RADIUS,
        PANEL_FILL.with_opacity(content.opacity),
        HAIRLINE,
        PANEL_BORDER,
    );

    // The header is always shown. Every section the settings ask for starts a gap below the
    // one above it.
    let metrics = content.metrics;
    let mut bottom = header(geometry, PADDING_Y, content);
    if metrics.intersects(Metrics::FPS.union(Metrics::FRAME_TIME)) {
        bottom = rate(geometry, bottom + SECTION_GAP, content);
    }
    if metrics.contains(Metrics::GRAPH) {
        bottom = graph(geometry, bottom + SECTION_GAP, content);
    }
    if metrics.intersects(Metrics::LOWS.union(Metrics::P99)) {
        bottom = figures(geometry, bottom + SECTION_GAP, content);
    }
    if let Some(end) = hardware(geometry, bottom + SECTION_GAP, visible_hardware(content)) {
        bottom = end;
    }
    if metrics.contains(Metrics::SPIKES) {
        bottom = spike(geometry, bottom + SECTION_GAP, content.spike);
    }
    if metrics.contains(Metrics::PRESENT) {
        bottom = footer(geometry, bottom + SECTION_GAP, content);
    }

    let size = [PANEL_WIDTH, bottom + PADDING_Y];
    geometry.resize_first([0.0, 0.0, size[0], size[1]]);
    size
}

/// Returns the hardware figures with the ones the settings turn off removed.
fn visible_hardware(content: &Content<'_>) -> Reading {
    let shown = |metric| content.metrics.contains(metric);
    let reading = content.hardware;

    Reading {
        gpu_load: reading.gpu_load.filter(|_| shown(Metrics::GPU)),
        cpu_load: reading.cpu_load.filter(|_| shown(Metrics::CPU)),
        vram_used: reading.vram_used.filter(|_| shown(Metrics::VRAM)),
        ..reading
    }
}

/// The smallest preset: the frame rate alone. Returns its size.
fn minimal(geometry: &mut Geometry, content: &Content<'_>) -> [f32; 2] {
    /// Space between the pill's edge and its content, horizontally and vertically.
    const PADDING: [f32; 2] = [11.0, 7.0];
    /// Space between the frame rate and its unit.
    const GAP: f32 = 6.0;

    let rate = content.snapshot.map(|snapshot| {
        label(format_args!(
            "{:.0}",
            snapshot.frame_time.as_secs_f32().recip()
        ))
    });
    let groups = [
        Some([
            Run::new(
                &MONO_500_17,
                rate.as_ref().map_or(UNKNOWN, Label::as_str),
                TEXT,
            )
            .spaced(MINIMAL_RATE_SPACING),
            Run::EMPTY,
        ]),
        Some([
            Run::new(&GEIST_500_10, "FPS", MUTED).spaced(UNIT_SPACING),
            Run::EMPTY,
        ]),
    ];

    strip(geometry, content.opacity, PADDING, GAP, &groups)
}

/// One line of figures for a screen edge. Returns its size.
fn compact(geometry: &mut Geometry, content: &Content<'_>) -> [f32; 2] {
    /// Space between the bar's edge and its content, horizontally and vertically.
    const PADDING: [f32; 2] = [14.0, 8.0];
    /// Space between two figures.
    const GAP: f32 = 16.0;

    let figures = content.snapshot.map(|snapshot| {
        let frame_time = snapshot.frame_time.as_secs_f32();
        [
            label(format_args!("{:.0}", frame_time.recip())),
            label(format_args!("{:.2}", frame_time * MILLIS_PER_SEC)),
            label(format_args!("{:.0}", snapshot.p99.as_secs_f32().recip())),
        ]
    });
    let figure = |index: usize| {
        figures
            .as_ref()
            .and_then(|figures| figures.get(index))
            .map_or(UNKNOWN, Label::as_str)
    };
    let hardware = visible_hardware(content);
    let gpu = hardware.gpu_load.map(|load| label(format_args!("{load}%")));
    let cpu = hardware.cpu_load.map(|load| label(format_args!("{load}%")));
    let shown = |metric| content.metrics.contains(metric);
    /// Returns the caption and the value of a load figure, if the system provides it.
    fn load<'a>(caption: &'static str, value: &'a Option<Label>) -> Option<[Run<'a>; 2]> {
        let value = value.as_ref()?;
        Some([
            Run::new(&GEIST_400_10, caption, DIM),
            Run::new(&MONO_400_13, value.as_str(), TEXT),
        ])
    }

    let groups = [
        shown(Metrics::FPS).then_some([
            Run::new(&MONO_500_16, figure(0), TEXT),
            Run::new(&GEIST_400_10, " FPS", DIM),
        ]),
        shown(Metrics::FRAME_TIME).then_some([
            Run::new(&MONO_400_13, figure(1), TEXT),
            Run::new(&GEIST_400_10, " ms", DIM),
        ]),
        shown(Metrics::LOWS).then_some([
            Run::new(&MONO_400_13, figure(2), TEXT),
            Run::new(&GEIST_400_10, " 1% low", DIM),
        ]),
        load("GPU ", &gpu),
        load("CPU ", &cpu),
    ];

    strip(geometry, content.opacity, PADDING, GAP, &groups)
}

/// A piece of text in one style, as part of a [`strip`].
#[derive(Clone, Copy)]
struct Run<'a> {
    face: &'static Face,
    text: &'a str,
    letter_spacing: f32,
    color: Color,
}

impl<'a> Run<'a> {
    /// A run that draws nothing, for a group with a single piece of text.
    const EMPTY: Self = Self::new(&GEIST_400_10, "", DIM);

    const fn new(face: &'static Face, text: &'a str, color: Color) -> Self {
        Self {
            face,
            text,
            letter_spacing: 0.0,
            color,
        }
    }

    /// Returns this run with `letter_spacing` added after every character.
    const fn spaced(mut self, letter_spacing: f32) -> Self {
        self.letter_spacing = letter_spacing;
        self
    }

    fn width(&self) -> f32 {
        self.face.width(self.text, self.letter_spacing)
    }
}

/// Lays out groups of text on one shared baseline inside a small rounded panel.
///
/// The runs of a group follow each other directly, and `gap` separates the groups. A group that
/// is `None` is left out. Returns the size of the panel.
fn strip(
    geometry: &mut Geometry,
    opacity: f32,
    padding: [f32; 2],
    gap: f32,
    groups: &[Option<[Run<'_>; 2]>],
) -> [f32; 2] {
    let runs = || {
        groups
            .iter()
            .flatten()
            .flatten()
            .filter(|run| !run.text.is_empty())
    };
    let above = runs().map(|run| run.face.ascent).max().unwrap_or(0);
    let below = runs().map(|run| run.face.descent).max().unwrap_or(0);
    let baseline = padding[1] + f32::from(above);

    geometry.rounded(
        [0.0; 4],
        STRIP_RADIUS,
        PANEL_FILL.with_opacity(opacity),
        HAIRLINE,
        PANEL_BORDER,
    );

    let mut pen = padding[0];
    for (index, group) in groups.iter().flatten().enumerate() {
        if index > 0 {
            pen += gap;
        }
        let mut x = pen.round();
        for run in group {
            x = geometry.text(
                run.face,
                run.text,
                x,
                baseline,
                run.letter_spacing,
                run.color,
            );
        }
        pen += group.iter().map(Run::width).sum::<f32>();
    }

    let size = [
        (pen + padding[0]).ceil(),
        baseline + f32::from(below) + padding[1],
    ];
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
fn rate(geometry: &mut Geometry, top: f32, content: &Content<'_>) -> f32 {
    // The three texts share a baseline, and the frame rate's line box is the tallest.
    let baseline = top + MONO_500_40.baseline_in(RATE_LINE_HEIGHT);
    let Some(snapshot) = content.snapshot else {
        return top + RATE_LINE_HEIGHT;
    };
    let frame_time = snapshot.frame_time.as_secs_f32();

    if content.metrics.contains(Metrics::FPS) {
        let frames_per_second = label(format_args!("{:.0}", frame_time.recip()));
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
    }

    if content.metrics.contains(Metrics::FRAME_TIME) {
        let milliseconds = label(format_args!("{:.2}", frame_time * MILLIS_PER_SEC));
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
fn figures(geometry: &mut Geometry, top: f32, content: &Content<'_>) -> f32 {
    let caption_line = GEIST_400_10.line_height();
    let value_line = MONO_400_13.line_height();
    let caption_baseline = top + GEIST_400_10.baseline_in(caption_line);
    let value_baseline = top + caption_line + CAPTION_GAP + MONO_400_13.baseline_in(value_line);

    // CAST: `FIGURE_COUNT` is a small constant.
    let gaps = FIGURE_GAP * (FIGURE_COUNT - 1) as f32;
    let column_width = (CONTENT_WIDTH - gaps) / FIGURE_COUNT as f32;

    let values = content.snapshot.map(|snapshot| {
        [
            label(format_args!("{:.0}", snapshot.p99.as_secs_f32().recip())),
            label(format_args!("{:.0}", snapshot.p99_9.as_secs_f32().recip())),
            label(format_args!(
                "{:.2} ms",
                snapshot.p99.as_secs_f32() * MILLIS_PER_SEC
            )),
        ]
    });
    // Each figure, with the setting that shows it. The shown ones fill the columns from the left.
    let figures = [
        ("1% low", Metrics::LOWS),
        ("0.1% low", Metrics::LOWS),
        ("P99", Metrics::P99),
    ];
    let shown = figures
        .into_iter()
        .enumerate()
        .filter(|&(_, (_, metric))| content.metrics.contains(metric));

    for (column, (figure, (caption, _))) in shown.enumerate() {
        // CAST: `column` is below `FIGURE_COUNT`.
        let x = PADDING_X + column as f32 * (column_width + FIGURE_GAP);
        geometry.text(&GEIST_400_10, caption, x, caption_baseline, 0.0, DIM);
        if let Some(value) = values.as_ref().and_then(|values| values.get(figure)) {
            geometry.text(&MONO_400_13, value.as_str(), x, value_baseline, 0.0, TEXT);
        }
    }

    top + caption_line + CAPTION_GAP + value_line
}

/// GPU load, CPU load and video memory, one row each. Returns the bottom edge of the section, or
/// `None` if the system provides none of the figures.
fn hardware(geometry: &mut Geometry, top: f32, reading: Reading) -> Option<f32> {
    let degrees = |temperature: Option<u16>| {
        temperature.map_or_else(
            || label(format_args!("")),
            |temperature| label(format_args!("  {temperature}\u{b0}C")),
        )
    };
    let memory = reading.vram_used.zip(reading.vram_total);
    // CAST: Byte counts of graphics memory are far within `f64` precision.
    let gibibytes = |bytes: u64| bytes as f64 / BYTES_PER_GIB;

    // Each row: its caption, its value, a dimmer detail after the value, and how full its bar is.
    let rows = [
        reading.gpu_load.map(|load| {
            (
                "GPU",
                label(format_args!("{load}%")),
                degrees(reading.gpu_temperature),
                f32::from(load) / 100.0,
            )
        }),
        reading.cpu_load.map(|load| {
            (
                "CPU",
                label(format_args!("{load}%")),
                degrees(reading.cpu_temperature),
                f32::from(load) / 100.0,
            )
        }),
        memory.filter(|&(_, total)| total > 0).map(|(used, total)| {
            (
                "VRAM",
                label(format_args!("{:.1}", gibibytes(used))),
                label(format_args!(" / {:.0} GB", gibibytes(total))),
                // CAST: A ratio between zero and one.
                (used as f64 / total as f64) as f32,
            )
        }),
    ];
    if rows.iter().all(Option::is_none) {
        return None;
    }

    geometry.solid([PADDING_X, top, CONTENT_WIDTH, HAIRLINE], RULE);
    let mut row_top = top + HAIRLINE + RULE_PADDING;
    let bar_left = PADDING_X + HARDWARE_CAPTION_WIDTH + HARDWARE_GAP;
    let bar_width =
        CONTENT_WIDTH - HARDWARE_CAPTION_WIDTH - HARDWARE_VALUE_WIDTH - 2.0 * HARDWARE_GAP;

    for (caption, value, detail, fill) in rows.into_iter().flatten() {
        let bar_top = row_top + (HARDWARE_ROW_HEIGHT - BAR_HEIGHT) / 2.0;
        let bar = [bar_left, bar_top, bar_width, BAR_HEIGHT];
        let filled = [
            bar_left,
            bar_top,
            bar_width * fill.clamp(0.0, 1.0),
            BAR_HEIGHT,
        ];
        let value_baseline = row_top + centered_baseline(&MONO_400_12, HARDWARE_ROW_HEIGHT);
        let value_left = PANEL_WIDTH
            - PADDING_X
            - MONO_400_12.width(value.as_str(), 0.0)
            - MONO_400_12.width(detail.as_str(), 0.0);

        geometry.text(
            &GEIST_400_10,
            caption,
            PADDING_X,
            row_top + centered_baseline(&GEIST_400_10, HARDWARE_ROW_HEIGHT),
            0.0,
            DIM,
        );
        geometry.rounded(bar, BAR_HEIGHT / 2.0, BAR_TRACK, 0.0, Color::TRANSPARENT);
        geometry.rounded(filled, BAR_HEIGHT / 2.0, MUTED, 0.0, Color::TRANSPARENT);
        let pen = geometry.text(
            &MONO_400_12,
            value.as_str(),
            value_left,
            value_baseline,
            0.0,
            TEXT,
        );
        geometry.text(&MONO_400_12, detail.as_str(), pen, value_baseline, 0.0, DIM);

        row_top += HARDWARE_ROW_HEIGHT + HARDWARE_ROW_GAP;
    }

    Some(row_top - HARDWARE_ROW_GAP)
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

    /// The height of the panel in the design, without the hardware rows.
    const DESIGN_HEIGHT: f32 = 256.0;
    /// The height the three hardware rows add: a gap, a rule, its padding, and the rows.
    const HARDWARE_HEIGHT: f32 = 12.0 + 1.0 + 12.0 + 3.0 * 16.0 + 2.0 * 8.0;

    /// A timeline of steady 2 ms frames.
    fn steady_timeline() -> Timeline {
        let mut timeline = Timeline::new();
        let mut now = Instant::now();
        for _ in 0..2000 {
            now += Duration::from_millis(2);
            timeline.record(now, Duration::from_millis(2));
        }
        timeline
    }

    /// The content of a running game, with every figure known.
    fn running_game(timeline: &Timeline, preset: Preset) -> Content<'_> {
        Content {
            preset,
            metrics: Metrics::ALL,
            hardware: Reading {
                gpu_load: Some(74),
                gpu_temperature: Some(58),
                cpu_load: Some(32),
                cpu_temperature: Some(62),
                vram_used: Some(4_080_218_931),
                vram_total: Some(17_163_091_968),
            },
            snapshot: Some(Snapshot {
                frame_time: Duration::from_micros(2053),
                typical: Duration::from_millis(2),
                p99: Duration::from_micros(2930),
                p99_9: Duration::from_micros(3500),
            }),
            timeline,
            spike: Some((Duration::from_micros(23_400), Duration::from_millis(800))),
            resolution: [2560, 1440],
            present_mode: "Immediate",
            engine: "DXVK 2.7",
            opacity: 0.86,
        }
    }

    /// Asserts that the first shape is a backdrop of `size` and that every shape lies within it.
    fn assert_contained(geometry: &Geometry, size: [f32; 2]) {
        assert_eq!(
            geometry.quads().first().map(|backdrop| backdrop.rect),
            Some([0.0, 0.0, size[0], size[1]])
        );
        for quad in geometry.quads() {
            let [x, y, third, fourth] = quad.rect;
            let (right, bottom) = if quad.kind == Kind::Line as u32 {
                (third, fourth)
            } else {
                (x + third, y + fourth)
            };
            assert!(x >= 0.0 && y >= 0.0, "{quad:?} starts outside the HUD");
            assert!(
                right <= size[0] && bottom <= size[1],
                "{quad:?} ends outside the HUD"
            );
        }
    }

    #[test]
    fn given_a_running_game_when_built_then_the_panel_has_the_designs_size_and_holds_everything() {
        let timeline = steady_timeline();
        let mut geometry = Geometry::new();

        let size = build(&mut geometry, &running_game(&timeline, Preset::Standard));

        assert_eq!(size, [PANEL_WIDTH, DESIGN_HEIGHT + HARDWARE_HEIGHT]);
        assert_contained(&geometry, size);
    }

    #[test]
    fn given_a_system_without_telemetry_when_built_then_the_hardware_rows_are_left_out() {
        let timeline = steady_timeline();
        let content = Content {
            hardware: Reading::default(),
            ..running_game(&timeline, Preset::Standard)
        };
        let mut geometry = Geometry::new();

        let size = build(&mut geometry, &content);

        assert_eq!(size, [PANEL_WIDTH, DESIGN_HEIGHT]);
        assert_contained(&geometry, size);
    }

    #[test]
    fn given_one_metric_when_built_then_only_its_section_joins_the_header() {
        // Padding, the header's line, a gap, the frame rate's line, padding.
        const HEIGHT: f32 = 14.0 + 13.0 + 12.0 + 40.0 + 14.0;
        let timeline = steady_timeline();
        let content = Content {
            metrics: Metrics::FPS,
            ..running_game(&timeline, Preset::Standard)
        };
        let mut geometry = Geometry::new();

        let size = build(&mut geometry, &content);

        assert_eq!(size, [PANEL_WIDTH, HEIGHT]);
        assert_contained(&geometry, size);
    }

    #[test]
    fn given_the_small_presets_when_built_then_each_is_one_line_that_holds_its_text() {
        // The line heights the design gives the two presets: the tallest text plus the padding.
        const MINIMAL_HEIGHT: f32 = 7.0 + 17.0 + 5.0 + 7.0;
        const COMPACT_HEIGHT: f32 = 8.0 + 16.0 + 5.0 + 8.0;
        let timeline = steady_timeline();
        let mut geometry = Geometry::new();

        let minimal = build(&mut geometry, &running_game(&timeline, Preset::Minimal));
        assert_eq!(minimal[1], MINIMAL_HEIGHT);
        assert_contained(&geometry, minimal);

        let compact = build(&mut geometry, &running_game(&timeline, Preset::Compact));
        assert_eq!(compact[1], COMPACT_HEIGHT);
        assert!(compact[0] > minimal[0]);
        assert_contained(&geometry, compact);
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
