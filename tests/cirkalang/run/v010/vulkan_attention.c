/* The SPIR-V code of the shaders vulkan_attention.<name>.comp, which the test
 * harness compiles with `glslc -mfmt=c` to <name>.spv.inc (FEAT-0331). */
#include <stddef.h>
#include <stdint.h>

const uint32_t attention_spv[] =
#include "attention.spv.inc"
;

size_t attention_spv_size(void) { return sizeof attention_spv; }
