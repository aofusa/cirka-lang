/* The SPIR-V code of the shaders vulkan_readback.<name>.vert / .frag, which the test
 * harness compiles with `glslc -mfmt=c` to <name>.vert.spv.inc /
 * <name>.frag.spv.inc (FEAT-0332). The symbols are named for the test
 * (BUG-0290): the interpreter loads the C helpers of all tests into one
 * process with global symbols. */
#include <stddef.h>
#include <stdint.h>

const uint32_t vulkan_readback_sprite_vert_spv[] =
#include "sprite.vert.spv.inc"
;

size_t vulkan_readback_sprite_vert_spv_size(void) { return sizeof vulkan_readback_sprite_vert_spv; }

const uint32_t vulkan_readback_sprite_frag_spv[] =
#include "sprite.frag.spv.inc"
;

size_t vulkan_readback_sprite_frag_spv_size(void) { return sizeof vulkan_readback_sprite_frag_spv; }
