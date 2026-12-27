// A vertex shader whose input at location 0 is a vec3, where the sprite
// vertex gives a vec2 (FEAT-0332): `graphicsPipeline` stops with `Invalid`.
#version 450
layout(location = 0) in vec3 pos;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec4 color;
layout(push_constant) uniform Target {
    vec2 size;
} target;
layout(location = 0) out vec2 fragUv;
layout(location = 1) out vec4 fragColor;

void main() {
    gl_Position = vec4(pos.xy / target.size * 2.0 - 1.0, pos.z, 1.0);
    fragUv = uv;
    fragColor = color;
}
