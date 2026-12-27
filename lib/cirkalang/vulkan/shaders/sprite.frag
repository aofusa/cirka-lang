// Sprites (FEAT-0332): the fragment shader of `Vulkan.spritePipeline`.
//
// The color of a sprite times its texture (set 0, binding 0). A sprite
// with a 1 x 1 white texture has the color of its vertices.
#version 450
layout(set = 0, binding = 0) uniform sampler2D tex;
layout(location = 0) in vec2 fragUv;
layout(location = 1) in vec4 fragColor;
layout(location = 0) out vec4 outColor;

void main() {
    outColor = fragColor * texture(tex, fragUv);
}
