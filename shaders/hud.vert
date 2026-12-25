// SPDX-License-Identifier: MIT
//
// Expands one HUD shape into a four-vertex strip. See `src/overlay/geometry.rs` for the shapes.
#version 450

const uint KIND_LINE = 3;

layout(push_constant) uniform Frame {
    // Maps pixels to normalised device coordinates: two over the target size.
    vec2 pixel_to_ndc;
    // Where the panel's top left corner sits on the target, in pixels.
    vec2 origin;
    // Nonzero if the target stores sRGB and expects linear colour from the shader.
    uint target_is_srgb;
} frame;

layout(location = 0) in vec4 in_rect;
layout(location = 1) in vec4 in_params;
layout(location = 2) in vec4 in_fill;
layout(location = 3) in vec4 in_border;
layout(location = 4) in uint in_kind;

// Position in panel pixels, for the distance computations in the fragment shader.
layout(location = 0) out vec2 out_position;
layout(location = 1) out vec2 out_atlas;
layout(location = 2) flat out vec4 out_rect;
layout(location = 3) flat out vec4 out_params;
// Colours leave this stage premultiplied and in the encoding the target expects.
layout(location = 4) flat out vec4 out_fill;
layout(location = 5) flat out vec4 out_border;
layout(location = 6) flat out uint out_kind;

vec3 srgb_to_linear(vec3 srgb) {
    vec3 low = srgb / 12.92;
    vec3 high = pow((srgb + 0.055) / 1.055, vec3(2.4));
    return mix(low, high, step(vec3(0.04045), srgb));
}

vec4 encode(vec4 color) {
    vec3 rgb = frame.target_is_srgb != 0 ? srgb_to_linear(color.rgb) : color.rgb;
    return vec4(rgb * color.a, color.a);
}

void main() {
    vec2 corner = vec2(gl_VertexIndex & 1, gl_VertexIndex >> 1);
    vec2 position;

    if (in_kind == KIND_LINE) {
        // A box around the segment: exactly its horizontal extent, so that neighbouring segments
        // of a curve never overlap, and its vertical extent grown by the stroke.
        float reach = in_params.x * 0.5 + 1.0;
        vec2 low = vec2(in_rect.x, min(in_rect.y, in_rect.w) - reach);
        vec2 high = vec2(in_rect.z, max(in_rect.y, in_rect.w) + reach);
        position = mix(low, high, corner);
    } else {
        position = in_rect.xy + corner * in_rect.zw;
    }

    out_position = position;
    out_atlas = mix(in_params.xy, in_params.zw, corner);
    out_rect = in_rect;
    out_params = in_params;
    out_fill = encode(in_fill);
    out_border = encode(in_border);
    out_kind = in_kind;

    gl_Position = vec4((frame.origin + position) * frame.pixel_to_ndc - 1.0, 0.0, 1.0);
}
