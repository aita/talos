/* the DPI disable protocol */
#include <stdio.h>
#include "svdpi.h"
#ifdef __cplusplus
extern "C" {
#endif

extern int sv_wait(int t);
extern int sv_now(void);

int c_worker(int id, int n) {
  for (int i = 0; i < n; i++) {
    printf("C %d: step %d at %d (disabled %d)\n", id, i, sv_now(), svIsDisabledState());
    fflush(stdout);
    if (sv_wait(10)) {
      printf("C %d: disabled (state %d)\n", id, svIsDisabledState());
      svAckDisabledState();
      printf("C %d: acknowledged (state %d)\n", id, svIsDisabledState());
      fflush(stdout);
      return 1;
    }
  }
  printf("C %d: finished at %d\n", id, sv_now());
  fflush(stdout);
  return 0;
}

/* ignores the disable */
int c_rude(void) {
  int r = sv_wait(100);
  printf("C rude: sv_wait returned %d\n", r);
  fflush(stdout);
  return 0;
}
#ifdef __cplusplus
}
#endif
