/* The path of the file that vulkan_image_png_stack writes and reads back
 * (BUG-0338): in $TMPDIR (else /tmp), named for the test and the process.
 * The symbol is named for the test (BUG-0290). */
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

const char *vulkan_image_png_stack_path(void) {
  static char path[4096];
  const char *dir = getenv("TMPDIR");
  if (dir == NULL || dir[0] == '\0') dir = "/tmp";
  snprintf(path, sizeof path, "%s/vulkan_image_png_stack.%ld.png", dir, (long)getpid());
  return path;
}
