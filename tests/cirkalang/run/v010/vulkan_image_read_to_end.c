/* The base of the paths of the files that vulkan_image_read_to_end writes
 * and reads back (FEAT-1049): in $TMPDIR (else /tmp), named for the test
 * and the process; and that directory, which `readBytes` must refuse. The
 * symbols are named for the test (BUG-0290). */
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static const char *tmp_dir(void) {
  const char *dir = getenv("TMPDIR");
  if (dir == NULL || dir[0] == '\0') dir = "/tmp";
  return dir;
}

const char *vulkan_image_read_base(void) {
  static char path[4096];
  snprintf(path, sizeof path, "%s/vulkan_image_read_to_end.%ld", tmp_dir(), (long)getpid());
  return path;
}

const char *vulkan_image_read_dir(void) { return tmp_dir(); }
