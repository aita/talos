/* C VPI test module for tests/vpi/force.sv: vpi_put_value with vpiForceFlag
 * and vpiReleaseFlag on variables written by an always_ff, an always_comb,
 * a continuous assignment and a process that calls a system task, and on
 * a net; vpiNoDelay and vpiInertialDelay writes of a variable an always_ff
 * writes; cbValueChange on all of them. Run by tests/run_vpi.sh on talos
 * and on vvp; the outputs are compared. */
#include <stdio.h>
#include <string.h>
#include <vpi_user.h>

static unsigned now(void) {
    s_vpi_time t = {vpiSimTime};
    vpi_get_time(NULL, &t);
    return t.low;
}

static void put(const char *name, const char *hex, PLI_INT32 flags, unsigned delay) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    s_vpi_value v;
    s_vpi_time t = {vpiSimTime, 0, delay};
    v.format = vpiHexStrVal;
    v.value.str = (PLI_BYTE8 *)hex;
    vpi_put_value(h, &v, delay ? &t : NULL, flags);
}

static void show(const char *what) {
    static const char *names[] = {"top.q", "top.c", "top.v", "top.n", "top.b", "top.p", "top.rq", "top.rc", "top.rv", "top.rn", "top.qq", 0};
    vpi_printf("%u %s:", now(), what);
    for (int i = 0; names[i]; i++) {
        s_vpi_value v = {vpiHexStrVal};
        vpi_get_value(vpi_handle_by_name((PLI_BYTE8 *)names[i], NULL), &v);
        vpi_printf(" %s=%s", names[i] + 4, v.value.str);
    }
    vpi_printf("\n");
}

static PLI_INT32 on_change(p_cb_data cb) {
    vpi_printf("%u change %s=%s\n", cb->time->low, vpi_get_str(vpiName, cb->obj), cb->value->value.str);
    return 0;
}

static PLI_INT32 force_b(PLI_BYTE8 *ud) {
    (void)ud;
    put("top.b", "ee", vpiForceFlag, 0);
    put("top.qq", "11", vpiForceFlag, 0);
    return 0;
}

static PLI_INT32 at(p_cb_data cb) {
    switch (now()) {
    case 32:
        show("before force");
        put("top.q", "aa", vpiForceFlag, 0);
        put("top.c", "bb", vpiForceFlag, 0);
        put("top.v", "cc", vpiForceFlag, 0);
        put("top.n", "dd", vpiForceFlag, 0);
        break;
    case 57:
        put("top.p", "77", vpiNoDelay, 0);
        show("deposit p");
        break;
    case 62:
        put("top.p", "66", vpiInertialDelay, 1);
        put("top.p", "55", vpiTransportDelay, 2);
        break;
    case 82:
        put("top.q", "00", vpiReleaseFlag, 0);
        put("top.c", "00", vpiReleaseFlag, 0);
        put("top.v", "00", vpiReleaseFlag, 0);
        put("top.n", "00", vpiReleaseFlag, 0);
        put("top.b", "00", vpiReleaseFlag, 0);
        put("top.qq", "00", vpiReleaseFlag, 0);
        break;
    default:
        show("probe");
    }
    (void)cb;
    return 0;
}

static PLI_INT32 start(p_cb_data d) {
    static const char *watch[] = {"top.q", "top.c", "top.v", "top.n", "top.b", "top.p", "top.rq", "top.rn", "top.qq", 0};
    static const unsigned times[] = {32, 33, 36, 46, 57, 62, 63, 64, 76, 78, 82, 83, 87, 92, 0};
    static s_vpi_time tt = {vpiSimTime};
    static s_vpi_value vv = {vpiHexStrVal};
    (void)d;
    for (int i = 0; watch[i]; i++) {
        s_cb_data cb;
        memset(&cb, 0, sizeof cb);
        cb.reason = cbValueChange;
        cb.cb_rtn = on_change;
        cb.obj = vpi_handle_by_name((PLI_BYTE8 *)watch[i], NULL);
        cb.time = &tt;
        cb.value = &vv;
        vpi_register_cb(&cb);
    }
    for (int i = 0; times[i]; i++) {
        s_vpi_time t = {vpiSimTime, 0, times[i]};
        s_cb_data cb;
        memset(&cb, 0, sizeof cb);
        cb.reason = cbAfterDelay;
        cb.cb_rtn = at;
        cb.time = &t;
        vpi_register_cb(&cb);
    }
    return 0;
}

static void reg(void) {
    s_vpi_systf_data tf;
    s_cb_data cb;
    memset(&tf, 0, sizeof tf);
    tf.type = vpiSysTask;
    tf.tfname = "$force_b";
    tf.calltf = force_b;
    vpi_register_systf(&tf);
    memset(&cb, 0, sizeof cb);
    cb.reason = cbStartOfSimulation;
    cb.cb_rtn = start;
    vpi_register_cb(&cb);
}

void (*vlog_startup_routines[])(void) = {reg, 0};
