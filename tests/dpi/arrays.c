/* unpacked array arguments: sized formals (C arrays) and open arrays */
#include <stdio.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

int a_sum4(const int a[4]) { return a[0] + a[1] + a[2] + a[3]; }
void a_fill4(int a[4]) { for (int i = 0; i < 4; i++) a[i] = (i + 1) * 11; }
void a_rev_bytes(char a[5]) { for (int i = 0; i < 2; i++) { char t = a[i]; a[i] = a[4 - i]; a[4 - i] = t; } }
double a_rsum(const double a[3]) { return a[0] + a[1] + a[2]; }

int o_sum(const svOpenArrayHandle h) {
  int s = 0;
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++) s += *(int *)svGetArrElemPtr1(h, i);
  return s;
}
void o_info(const svOpenArrayHandle h) {
  printf("C: dims %d left %d right %d low %d high %d size %d incr %d bytes %d\n", svDimensions(h), svLeft(h, 1), svRight(h, 1),
         svLow(h, 1), svHigh(h, 1), svSize(h, 1), svIncrement(h, 1), svSizeOfArray(h));
  fflush(stdout);
}
/* the element at svLeft */
int o_first(const svOpenArrayHandle h) { return *(int *)svGetArrElemPtr1(h, svLeft(h, 1)); }
void o_scale(const svOpenArrayHandle h, int k) {
  int *p = (int *)svGetArrayPtr(h);
  for (int i = 0; i < svSize(h, 1); i++) p[i] *= k;
}
void o_square(const svOpenArrayHandle in, const svOpenArrayHandle out) {
  for (int i = svLow(in, 1); i <= svHigh(in, 1); i++) {
    int x = *(int *)svGetArrElemPtr1(in, i);
    *(int *)svGetArrElemPtr1(out, i) = x * x;
  }
}
/* bit [11:0] elements: canonical svBitVecVal per element */
void o_bitvec(const svOpenArrayHandle h) {
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++) {
    svBitVecVal v;
    svGetBitArrElem1VecVal(&v, h, i);
    v = (v + 0x101) & 0xfff;
    svPutBitArrElem1VecVal(h, &v, i);
  }
  printf("C: packed dim [%d:%d]\n", svLeft(h, 0), svRight(h, 0));
  fflush(stdout);
}
/* logic [3:0] elements: svLogicVecVal per element */
void o_logicvec(const svOpenArrayHandle h) {
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++) {
    svLogicVecVal v;
    svGetLogicArrElem1VecVal(&v, h, i);
    printf("C: [%d] aval %x bval %x\n", i, v.aval & 0xf, v.bval & 0xf);
    v.aval = ~v.aval & 0xf;
    v.bval = 0;
    svPutLogicArrElem1VecVal(h, &v, i);
  }
  fflush(stdout);
}
/* scalar bit / logic elements */
int o_bits(const svOpenArrayHandle h) {
  int n = 0;
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++) {
    n += svGetBitArrElem1(h, i);
    svPutBitArrElem1(h, !svGetBitArrElem1(h, i), i);
  }
  return n;
}
void o_logics(const svOpenArrayHandle h) {
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++) {
    svLogic l = svGetLogicArrElem(h, i);
    svPutLogicArrElem(h, (svLogic)((l + 1) & 3), i);
  }
}
double o_rsum(const svOpenArrayHandle h) {
  double s = 0;
  for (int i = 0; i < svSize(h, 1); i++) s += ((double *)svGetArrayPtr(h))[i];
  return s;
}
void o_strings(const svOpenArrayHandle h) {
  for (int i = svLow(h, 1); i <= svHigh(h, 1); i++) printf("C: str[%d] = %s\n", i, *(const char **)svGetArrElemPtr1(h, i));
  fflush(stdout);
}
#ifdef __cplusplus
}
#endif
