/* VPI routines called from DPI-C imports (see vpi_names.sv) */
#include <stdio.h>
#include "svdpi.h"
#include "sv_vpi_user.h"

static int range(vpiHandle h, PLI_INT32 which) {
  s_vpi_value v = {vpiIntVal};
  vpiHandle r = vpi_handle(which, h);
  if (!r) return -1;
  vpi_get_value(r, &v);
  return v.value.integer;
}

void probe(const char *name) {
  vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
  if (!h) {
    printf("%s: not found\n", name);
    fflush(stdout);
    return;
  }
  s_vpi_value v = {vpiHexStrVal};
  vpi_get_value(h, &v);
  printf("%s: %s %s size %d value %s", name, vpi_get_str(vpiType, h), vpi_get_str(vpiFullName, h), vpi_get(vpiSize, h), v.value.str);
  if (vpi_get(vpiType, h) == vpiPartSelect) {
    vpiHandle p = vpi_handle(vpiParent, h);
    printf(" [%d:%d] of %s", range(h, vpiLeftRange), range(h, vpiRightRange), p ? vpi_get_str(vpiFullName, p) : "?");
  }
  printf("\n");
  fflush(stdout);
}

void put(const char *name, const char *hex, int flag) {
  vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
  s_vpi_value v = {vpiHexStrVal};
  v.value.str = (PLI_BYTE8 *)hex;
  vpi_put_value(h, &v, NULL, flag);
  if (flag == vpiReleaseFlag)
    printf("released %s: value %s\n", name, v.value.str);
  fflush(stdout);
}

static PLI_INT32 changed(p_cb_data cb) {
  printf("change of %s: %s\n", vpi_get_str(vpiFullName, cb->obj), cb->value->value.str);
  fflush(stdout);
  return 0;
}

void watch(const char *name) {
  static s_vpi_time t = {vpiSuppressTime};
  static s_vpi_value v = {vpiBinStrVal};
  s_cb_data cb = {cbValueChange, changed};
  cb.obj = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
  cb.time = &t;
  cb.value = &v;
  vpi_register_cb(&cb);
}
