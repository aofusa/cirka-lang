/* The SPIR-V code of the shaders vulkan_staging.<name>.comp, which the test
 * harness compiles with `glslc -mfmt=c` to <name>.spv.inc (FEAT-0331). */
#include <stddef.h>
#include <stdint.h>

const uint32_t axpb_spv[] =
#include "axpb.spv.inc"
;

size_t axpb_spv_size(void) { return sizeof axpb_spv; }
