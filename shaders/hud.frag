// SPDX-License-Identifier: MIT
//
// Shades one HUD shape. Colours arrive premultiplied, and the pipeline blends them as such.
#version 450

const uint KIND_SOLID = 0;
const uint KIND_GLYPH = 1;
const uint KIND_BOX = 2;
const uint KIND_LINE = 3;

layout(set = 0, binding = 0) uniform sampler2D atlas;

layout(location = 0) in vec2 in_position;
layout(location = 1) in vec2 in_atlas;
layout(location = 2) flat in vec4 in_rect;
layout(location = 3) flat in vec4 in_params;
layout(location = 4) flat in vec4 in_fill;
layout(location = 5) flat in vec4 in_border;
layout(location = 6) flat in uint in_kind;

layout(location = 0) out vec4 out_color;

// Signed distance from `point` to the edge of a rounded rectangle centred on the origin.
float rounded_box_distance(vec2 point, vec2 half_size, float radius) {
    vec2 outside = abs(point) - (half_size - radius);
    return length(max(outside, 0.0)) + min(max(outside.x, outside.y), 0.0) - radius;
}

// Distance from `point` to the segment from `from` to `to`.
float segment_distance(vec2 point, vec2 from, vec2 to) {
    vec2 along = to - from;
    float t = clamp(dot(point - from, along) / dot(along, along), 0.0, 1.0);
    return distance(point, from + along * t);
}

void main() {
    switch (in_kind) {
    case KIND_GLYPH:
        out_color = in_fill * texture(atlas, in_atlas).r;
        break;
    case KIND_BOX: {
        vec2 half_size = in_rect.zw * 0.5;
        float distance_to_edge =
            rounded_box_distance(in_position - (in_rect.xy + half_size), half_size, in_params.x);
        // One pixel of coverage ramp, centred on the edge.
        float coverage = clamp(0.5 - distance_to_edge, 0.0, 1.0);
        // The border is painted over the fill, in the band `in_params.y` wide inside the edge.
        float in_border_band = clamp(distance_to_edge + in_params.y + 0.5, 0.0, 1.0);
        vec4 border_over_fill = in_border + in_fill * (1.0 - in_border.a);
        out_color = mix(in_fill, border_over_fill, in_border_band) * coverage;
        break;
    }
    case KIND_LINE: {
        float distance_to_line = segment_distance(in_position, in_rect.xy, in_rect.zw);
        out_color = in_fill * clamp(in_params.x * 0.5 + 0.5 - distance_to_line, 0.0, 1.0);
        break;
    }
    default:
        out_color = in_fill;
        break;
    }
}
