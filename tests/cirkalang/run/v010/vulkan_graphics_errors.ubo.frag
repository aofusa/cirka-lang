// A fragment shader with a uniform buffer at binding 1 besides its
// texture (FEAT-0332): `graphicsPipeline` stops with `Invalid`.
#version 450
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(set = 0, binding = 1) uniform Tint {
    vec4 tint;
} tint;
layout(location = 0) in vec2 fragUv;
layout(location = 1) in vec4 fragColor;
layout(location = 0) out vec4 outColor;

void main() {
    outColor = fragColor * texture(tex, fragUv) * tint.tint;
}
