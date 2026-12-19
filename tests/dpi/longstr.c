/* long strings across the DPI-C boundary */
#include <stdlib.h>
#include <string.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern const char *sv_long(const char *s, int n);

int c_strlen(const char *s) { return (int)strlen(s); }

int c_count(const char *s, char c) {
  int n = 0;
  for (; *s; s++) n += *s == c;
  return n;
}

const char *c_make(int n, char c) {
  static char *buf;
  free(buf);
  buf = (char *)malloc(n + 1);
  memset(buf, c, n);
  buf[n] = 0;
  return buf;
}

void c_twice(const char *s, const char **o, const char **io) {
  static char *b1, *b2;
  size_t n = strlen(s), m = strlen(*io);
  free(b1);
  free(b2);
  b1 = (char *)malloc(2 * n + 1);
  memcpy(b1, s, n);
  memcpy(b1 + n, s, n + 1);
  b2 = (char *)malloc(m + 3);
  memcpy(b2, *io, m);
  memcpy(b2 + m, "!!", 3);
  *o = b1;
  *io = b2;
}

int c_call_sv(int n) {
  const char *r = sv_long("xyz", n);
  return (int)strlen(r) + (r[3 * n - 1] == 'z');
}

#ifdef __cplusplus
}
#endif
