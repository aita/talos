/* enums and typedefs: C types by the declared base type */
#include <stdio.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern int sv_locals(int p, int r, int *a0);
extern svBitVecVal sv_enum(const svBitVecVal *p, char r);

void c_el(const svLogicVecVal *x, svLogicVecVal *y) {
  y->aval = (x->aval & 0xffff) == 0x1234 && (x->bval & 0xffff) == 0 ? 0xbeef : 0x1234;
  y->bval = 0;
}

svBitVecVal c_eb(const svBitVecVal *x, svBitVecVal *y) {
  *y = (*x & 0xff) == 0x10 ? 0xf0 : 0x10;
  return *x & 0xff;
}

void c_ew(const svBitVecVal *x, svBitVecVal *y) {
  y[0] = x[1];
  y[1] = x[0];
}

char c_ey(char x, char *y) {
  *y = x == -3 ? 5 : -3;
  return x;
}

unsigned short c_es(unsigned short x) { return x == 1000 ? 60000 : 1000; }

int c_em(int x) { return x == -7 ? 9 : -7; }

svBitVecVal c_u32(const svBitVecVal *x, svBitVecVal *y) {
  *y = *y + 1;
  return *x ^ 0xffffffff;
}

svBitVecVal c_sb(const svBitVecVal *x) {
  signed char v = (signed char)(*x & 0xff);
  return (svBitVecVal)(unsigned char)(v * 3);
}

unsigned long long c_u64(unsigned long long x) { return ~x; }

int c_calls(int p) {
  int a = 0;
  int m = sv_locals(6, 2, &a);
  svBitVecVal e = 0x10;
  svBitVecVal r = sv_enum(&e, (char)0xe0);
  printf("C: locals %d %d enum %02x\n", m, a, r & 0xff);
  return p + 1;
}

#ifdef __cplusplus
}
#endif
