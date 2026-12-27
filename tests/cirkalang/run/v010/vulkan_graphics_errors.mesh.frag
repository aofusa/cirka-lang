// Meshes (FEAT-0332): the fragment shader of `Vulkan.meshPipeline`, which
// writes the color that the vertex shader lit.
#version 450
layout(location = 0) in vec4 fragColor;
layout(location = 0) out vec4 outColor;

void main() {
    outColor = fragColor;
}
