/* context imports: scopes, user data, calling exports in another scope */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern int sv_id(void);
extern void sv_set(int v);

static int key;

/* Verilator prefixes hierarchical scope names with "TOP."; drop it so the
   output compares equal across simulators */
static const char *nm(svScope s) {
  const char *n = svGetNameFromScope(s);
  return strncmp(n, "TOP.", 4) == 0 ? n + 4 : n;
}

void c_where(void) {
  svScope s = svGetScope();
  printf("C: in %s, id %d\n", nm(s), sv_id());
  fflush(stdout);
}

void c_scope_name(void) {
  printf("C: in %s\n", nm(svGetScope()));
  fflush(stdout);
}

/* per-instance state through svPutUserData / svGetUserData */
int c_accum(int v) {
  svScope s = svGetScope();
  int *p = (int *)svGetUserData(s, &key);
  if (!p) {
    p = (int *)calloc(1, sizeof(int));
    svPutUserData(s, &key, p);
  }
  *p += v;
  return *p;
}

/* call the exports of another instance through svSetScope; path is
   relative to the calling scope */
void c_poke(const char *path, int v) {
  char full[256];
  snprintf(full, sizeof full, "%s.%s", svGetNameFromScope(svGetScope()), path);
  svScope s = svGetScopeFromName(full);
  if (!s) {
    printf("C: no scope %s\n", full);
    fflush(stdout);
    return;
  }
  svScope old = svSetScope(s);
  sv_set(v);
  printf("C: set %s (id %d) to %d, was in %s\n", nm(svGetScope()), sv_id(), v, nm(old));
  fflush(stdout);
  svSetScope(old);
}

const char *c_version(void) { return svDpiVersion(); }
#ifdef __cplusplus
}
#endif
