/* value-change callbacks on variables written more than once in one
   process step (tests/vpi/glitch.sv): each change is reported, with the
   value the object changed to (the callback's value; the callbacks run
   once the writing process has suspended, so reading the object then gives
   its last value) */
#include <stdio.h>
#include <string.h>
#include "vpi_user.h"

static PLI_INT32 changed(p_cb_data cb)
{
  vpiHandle h = cb->obj;
  vpi_printf("%u %s: %s\n", (unsigned)cb->time->low,
             vpi_get_str(vpiFullName, h), cb->value->value.str);
  return 0;
}

static void watch(vpiHandle h)
{
  static s_vpi_time t = {vpiSimTime};
  static s_vpi_value val = {vpiBinStrVal};
  s_cb_data cb;
  memset(&cb, 0, sizeof cb);
  cb.reason = cbValueChange;
  cb.cb_rtn = changed;
  cb.obj = h;
  cb.time = &t;
  cb.value = &val;
  vpi_register_cb(&cb);
}

static PLI_INT32 watch_all(PLI_BYTE8 *u)
{
  (void)u;
  const char *names[] = {"glitch.s", "glitch.v", "glitch.cnt", "glitch.f", "glitch.w"};
  for (unsigned i = 0; i < sizeof names / sizeof *names; i++)
    watch(vpi_handle_by_name((PLI_BYTE8 *)names[i], NULL));
  vpiHandle v = vpi_handle_by_name("glitch.v", NULL);
  watch(vpi_handle_by_index(v, 0));
  vpiHandle m = vpi_handle_by_name("glitch.mem", NULL);
  watch(vpi_handle_by_index(m, 2));
  return 0;
}

static void reg(void)
{
  s_vpi_systf_data tf;
  memset(&tf, 0, sizeof tf);
  tf.type = vpiSysTask;
  tf.tfname = "$watch_all";
  tf.calltf = watch_all;
  vpi_register_systf(&tf);
}

void (*vlog_startup_routines[])(void) = {reg, 0};
