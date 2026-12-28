/* The SPIR-V code of the shaders game_run_limit.<name>.vert / .frag, which the
 * test harness compiles with `glslc -mfmt=c` to <name>.vert.spv.inc /
 * <name>.frag.spv.inc (FEAT-0338), and a path for the picture that the test
 * writes and reads back: in $TMPDIR (else /tmp), named for the test and the
 * process. The symbols are named for the test (BUG-0290): the interpreter
 * loads the C helpers of all tests into one process with global symbols. */
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

const uint32_t game_run_limit_sprite_vert_spv[] =
#include "sprite.vert.spv.inc"
;

size_t game_run_limit_sprite_vert_spv_size(void) { return sizeof game_run_limit_sprite_vert_spv; }

const uint32_t game_run_limit_sprite_frag_spv[] =
#include "sprite.frag.spv.inc"
;

size_t game_run_limit_sprite_frag_spv_size(void) { return sizeof game_run_limit_sprite_frag_spv; }

const char *game_run_limit_png_path(void) {
  static char path[4096];
  const char *dir = getenv("TMPDIR");
  if (dir == NULL || dir[0] == '\0') dir = "/tmp";
  snprintf(path, sizeof path, "%s/game_run_limit.%ld.png", dir, (long)getpid());
  return path;
}
