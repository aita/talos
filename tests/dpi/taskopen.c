/* exported tasks with open array arguments, called from an imported task
   with the handles of its own open array formals */
#include <stdio.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern int sv_osum(const svOpenArrayHandle a, int *total);
extern int sv_oscale(const svOpenArrayHandle b, int k);
extern int sv_ofill(const svOpenArrayHandle r);

int c_open(const svOpenArrayHandle a, const svOpenArrayHandle b, const svOpenArrayHandle r) {
  int total = -1, i;
  if (sv_osum(a, &total)) return 1;
  printf("C: total %d\n", total);
  if (sv_oscale(b, 3)) return 1;
  for (i = svLow(b, 1); i <= svHigh(b, 1); i++)
    printf("C: b[%d] = %d\n", i, *(char *)svGetArrElemPtr1(b, i));
  if (sv_ofill(r)) return 1;
  for (i = svLow(r, 1); i <= svHigh(r, 1); i++)
    printf("C: r[%d] = %.2f\n", i, *(double *)svGetArrElemPtr1(r, i));
  return 0;
}
#ifdef __cplusplus
}
#endif
