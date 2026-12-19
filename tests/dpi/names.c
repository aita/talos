/* exports whose formals are named like C keywords */
#include <stdio.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern int sv_kw(int c, double f, long long l, int *d, char s);
extern int sv_locals(int p, int r, int *t);
extern int sv_task_kw(int u, int *s);

int c_names(int p, int *q) {
  int d = 0, t = 0, s = 0;
  int k = sv_kw(1, 2.0, 3, &d, 4);
  int m = sv_locals(6, 2, &t);
  sv_task_kw(41, &s);
  printf("C: kw %d %d locals %d %d task %d\n", k, d, m, t, s);
  *q = p + 1;
  return 0;
}

#ifdef __cplusplus
}
#endif
