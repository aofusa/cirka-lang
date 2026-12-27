/* A path for the file that vulkan_image_codecs writes and reads back
 * (FEAT-0332): in $TMPDIR (else /tmp), named for the test and the process;
 * and that directory, which `readBytes` must refuse. The symbols are named
 * for the test (BUG-0290). */
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

const char *vulkan_image_codecs_path(void) {
  static char path[4096];
  const char *dir = getenv("TMPDIR");
  if (dir == NULL || dir[0] == '\0') dir = "/tmp";
  snprintf(path, sizeof path, "%s/vulkan_image_codecs.%ld.png", dir, (long)getpid());
  return path;
}

const char *vulkan_image_codecs_dir(void) {
  const char *dir = getenv("TMPDIR");
  if (dir == NULL || dir[0] == '\0') dir = "/tmp";
  return dir;
}
