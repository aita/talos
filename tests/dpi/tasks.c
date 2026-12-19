/* imported tasks that consume time by calling exported tasks */
#include <stdio.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern int sv_delay(int n);
extern int sv_wait_clk(int n);
extern int sv_read(int *v);
extern int sv_write(int v);
extern int sv_now(void);
extern int sv_tick_fn(int x);

/* a bus master: waits, writes and reads through SystemVerilog tasks */
int c_master(int id, int n, int *sum) {
  int s = 0;
  for (int i = 0; i < n; i++) {
    sv_delay(id * 3 + 1);
    sv_write(id * 100 + i);
    sv_wait_clk(1);
    int v;
    sv_read(&v);
    s += v;
    printf("C master %d (%s) at %d: wrote %d read %d\n", id, svGetNameFromScope(svGetScope()), sv_now(), id * 100 + i, v);
    fflush(stdout);
  }
  *sum = s;
  return 0;
}

/* an imported task that calls an exported function only (no time) */
int c_quick(int x, int *y) {
  *y = sv_tick_fn(x) + 1;
  return 0;
}

/* nested: imported task -> exported task -> imported task */
extern int sv_outer(int depth);
int c_nest(int depth) {
  printf("C nest %d at %d\n", depth, sv_now());
  fflush(stdout);
  if (depth > 0) sv_outer(depth - 1);
  return 0;
}
#ifdef __cplusplus
}
#endif
