/* exported functions: called from C inside context imports */
#include <stdio.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern int sv_add(int a, int b);
extern void sv_split(int x, int *hi, int *lo);
extern void sv_bump(int *x);
extern double sv_scale(double x, double k);
extern const char *sv_name(int i);
extern void sv_vec(const svBitVecVal *a, svBitVecVal *b);
extern void sv_lvec(const svLogicVecVal *a, svLogicVecVal *b);
extern long long sv_fact(int n);
extern svBit sv_parity(const svBitVecVal *a);
extern int c_alias_of_sv_mul(int a, int b);
extern void sv_log(const char *msg);
extern int sv_counter(void);

int c_calls(int n) {
  int hi, lo, x = 5;
  sv_split(0x12345678, &hi, &lo);
  sv_bump(&x);
  printf("C: add %d split %x %x bump %d scale %g\n", sv_add(n, 1), hi, lo, x, sv_scale(1.5, 4.0));
  for (int i = 0; i < 3; i++) printf("C: name %d = %s\n", i, sv_name(i));
  svBitVecVal a[3] = {0x11111111, 0x22222222, 0x3}, b[3] = {0, 0, 0};
  sv_vec(a, b);
  printf("C: vec %08x %08x %x\n", b[0], b[1], b[2]);
  printf("C: parity %d\n", sv_parity(a));
  printf("C: mul %d\n", c_alias_of_sv_mul(6, 7));
  fflush(stdout);
  return 0;
}

int c_lvec(void) {
  svLogicVecVal a[2] = {{0x0000ffff, 0x00ff00ff}, {0x5, 0xa}}, b[2];
  sv_lvec(a, b);
  printf("C: lvec %08x/%08x %x/%x\n", b[0].aval, b[0].bval, b[1].aval & 0xf, b[1].bval & 0xf);
  fflush(stdout);
  return 0;
}

/* import -> export -> import recursion */
long long c_fact(int n) { return n <= 1 ? 1 : n * sv_fact(n - 1); }

void c_log_many(int n) {
  char buf[32];
  for (int i = 0; i < n; i++) {
    snprintf(buf, sizeof buf, "message %d", i);
    sv_log(buf);
  }
}

int c_count3(void) { sv_counter(); sv_counter(); return sv_counter(); }
#ifdef __cplusplus
}
#endif
