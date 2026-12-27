// A vertex shader that samples a texture, which a pipeline does not
// declare in the vertex stage (FEAT-0332): `graphicsPipeline` stops with
// `Invalid`.
#version 450
layout(set = 0, binding = 0) uniform sampler2D heights;
layout(location = 0) in vec2 pos;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec4 color;
layout(push_constant) uniform Target {
    vec2 size;
} target;
layout(location = 0) out vec2 fragUv;
layout(location = 1) out vec4 fragColor;

void main() {
    float h = textureLod(heights, uv, 0.0).r;
    gl_Position = vec4(pos / target.size * 2.0 - 1.0, h, 1.0);
    fragUv = uv;
    fragColor = color;
}
