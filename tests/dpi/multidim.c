/* multi-dimensional open arrays, open packed dimensions, exported
 * functions with array arguments, svGetCallerInfo */
#include <stdio.h>
#include <string.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern int sv_sum4(const int *a);
extern void sv_fill3(int *a, int base);
/* not exported in the Verilator build */
extern int sv_open_sum(const svOpenArrayHandle a) __attribute__((weak));

void m_info(const svOpenArrayHandle h) {
  printf("C: dims %d", svDimensions(h));
  for (int d = 1; d <= svDimensions(h); d++) printf(" [%d:%d] size %d", svLeft(h, d), svRight(h, d), svSize(h, d));
  printf("\n");
  fflush(stdout);
}
int m_sum2(const svOpenArrayHandle h) {
  int s = 0;
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++)
    for (int j = svLow(h, 2); j <= svHigh(h, 2); j++) s += *(int *)svGetArrElemPtr2(h, i, j) * (j + 1);
  return s;
}
void m_set2(const svOpenArrayHandle h, int k) {
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++)
    for (int j = svLow(h, 2); j <= svHigh(h, 2); j++) *(int *)svGetArrElemPtr(h, i, j) = k * (i + 1) + j;
}
int m_sum3(const svOpenArrayHandle h) {
  int s = 0;
  for (int i = 0; i < 2; i++)
    for (int j = 0; j < 2; j++)
      for (int k = 0; k < 2; k++) s += *(char *)svGetArrElemPtr3(h, i, j, k) * (i + 1);
  return s;
}
void m_logic2(const svOpenArrayHandle h) {
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++)
    for (int j = svLow(h, 2); j <= svHigh(h, 2); j++) {
      svLogicVecVal v;
      svGetLogicArrElem2VecVal(&v, h, i, j);
      v.aval = ~v.aval & 0xff;
      svPutLogicArrElemVecVal(h, &v, i, j);
    }
}
/* an open packed dimension: the vector itself */
int p_bits(const svOpenArrayHandle h) {
  const svBitVecVal *v = (const svBitVecVal *)svGetArrayPtr(h);
  int w = svSize(h, 0), n = 0;
  printf("C: packed [%d:%d] dims %d\n", svLeft(h, 0), svRight(h, 0), svDimensions(h));
  fflush(stdout);
  for (int i = 0; i < w; i++) n += svGetBitselBit(v, i);
  return n;
}
void p_inv(const svOpenArrayHandle h) {
  svLogicVecVal *v = (svLogicVecVal *)svGetArrayPtr(h);
  v->aval = ~v->aval & ((1u << svSize(h, 0)) - 1);
}
int p_arr(const svOpenArrayHandle h) {
  int s = 0;
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++) {
    svBitVecVal v;
    svGetBitArrElem1VecVal(&v, h, i);
    s = s * 8 + (int)v;
  }
  return s;
}
void c_call_exports(const svOpenArrayHandle h) {
  int a[4] = {1, 2, 3, 4}, b[3] = {0, 0, 0};
  if (sv_open_sum) printf("C: sv_open_sum %d\n", sv_open_sum(h));
  printf("C: sv_sum4 %d\n", sv_sum4(a));
  sv_fill3(b, 40);
  printf("C: sv_fill3 %d %d %d\n", b[0], b[1], b[2]);
  fflush(stdout);
}
void c_where(void) {
  const char *f = 0;
  int l = 0;
  if (svGetCallerInfo(&f, &l)) {
    const char *b = strrchr(f, '/');
    printf("C: called from %s:%d\n", b ? b + 1 : f, l);
  } else {
    printf("C: no caller info\n");
  }
  fflush(stdout);
}
#ifdef __cplusplus
}
#endif
