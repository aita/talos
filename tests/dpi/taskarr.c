/* exported tasks with array arguments, called from an imported task */
#include <stdio.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern int sv_sum(const int *a, long long *total);
extern int sv_scale(int *a, int k);
extern int sv_pairs(const char *lo, double *r);

int c_fill(int n) {
  int a[4] = {n, n + 1, n + 2, n + 3};
  long long total = -1;
  int b[3] = {1, 2, 3};
  char lo[2] = {10, -3};
  double r[2] = {0, 0};
  if (sv_sum(a, &total)) return 1;
  printf("C: sum %lld\n", total);
  if (sv_scale(b, n)) return 1;
  printf("C: scaled %d %d %d\n", b[0], b[1], b[2]);
  if (sv_pairs(lo, r)) return 1;
  printf("C: pairs %.2f %.2f\n", r[0], r[1]);
  return 0;
}
#ifdef __cplusplus
}
#endif
