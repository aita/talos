/* Second C VPI test module: vpiStrengthVal, vpiPort iteration, named
 * events (iteration, value-change callbacks, triggering with
 * vpi_put_value), tasks / functions in scopes, cbForce / cbRelease. Run by
 * tests/run_vpi.sh; compared with tests/vpi/more.expect. */
#include <stdio.h>
#include <string.h>
#include <vpi_user.h>
#ifndef vpiLowConn
#define vpiHighConn 76
#define vpiLowConn 80
#endif

static const char *str_name(int s) {
    switch (s) {
    case vpiSupplyDrive: return "Su";
    case vpiStrongDrive: return "St";
    case vpiPullDrive: return "Pu";
    case vpiLargeCharge: return "La";
    case vpiWeakDrive: return "We";
    case vpiMediumCharge: return "Me";
    case vpiSmallCharge: return "Sm";
    case vpiHiZ: return "Hi";
    case 0: return "--";
    default: return "??";
    }
}

static void show_strength(const char *name) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)name, NULL);
    s_vpi_value v;
    if (!h) { printf("%s: no handle\n", name); return; }
    v.format = vpiStrengthVal;
    vpi_get_value(h, &v);
    int n = vpi_get(vpiSize, h);
    printf("%s:", name);
    for (int i = n - 1; i >= 0; i--) {
        s_vpi_strengthval *s = &v.value.strength[i];
        printf(" %c(%s,%s)", "01zx"[s->logic], str_name(s->s0), str_name(s->s1));
    }
    printf("\n");
}

static PLI_INT32 probe(PLI_BYTE8 *ud) {
    (void)ud;
    s_vpi_time t;
    t.type = vpiSimTime;
    vpi_get_time(NULL, &t);
    printf("probe at %u\n", t.low);
    show_strength("top.p");
    show_strength("top.wk");
    show_strength("top.v2");
    show_strength("top.t1");
    show_strength("top.r");
    show_strength("top.y");
    return 0;
}

static PLI_INT32 ev_cb(p_cb_data d) {
    s_vpi_time t;
    t.type = vpiSimTime;
    vpi_get_time(NULL, &t);
    printf("%u cbValueChange on event %s\n", t.low, vpi_get_str(vpiName, d->obj));
    return 0;
}

static PLI_INT32 trigger(PLI_BYTE8 *ud) {
    (void)ud;
    vpiHandle h = vpi_handle_by_name("top.ev2", NULL);
    s_vpi_value v;
    v.format = vpiSuppressVal;
    vpi_put_value(h, &v, NULL, vpiNoDelay);
    return 0;
}

static PLI_INT32 force_cb(p_cb_data d) {
    s_vpi_time t;
    t.type = vpiSimTime;
    vpi_get_time(NULL, &t);
    printf("%u %s %s", t.low, d->reason == cbForce ? "cbForce" : "cbRelease", d->obj ? vpi_get_str(vpiFullName, d->obj) : "(null)");
    if (d->value) printf(" value=%s", d->value->value.str);
    printf("\n");
    return 0;
}

static PLI_INT32 do_force(PLI_BYTE8 *ud) {
    (void)ud;
    vpiHandle h = vpi_handle_by_name("top.r", NULL);
    s_vpi_value v;
    v.format = vpiHexStrVal;
    v.value.str = "a5";
    vpi_put_value(h, &v, NULL, vpiForceFlag);
    vpi_put_value(h, &v, NULL, vpiReleaseFlag);
    return 0;
}

static void ports(vpiHandle mod) {
    vpiHandle it = vpi_iterate(vpiPort, mod), p;
    static const char *dirs[] = {"?", "input", "output", "inout", "mixed", "none"};
    if (!it) { printf("no ports\n"); return; }
    while ((p = vpi_scan(it))) {
        int d = vpi_get(vpiDirection, p);
        printf("port %s index %d %s size %d %s", vpi_get_str(vpiName, p), (int)vpi_get(vpiPortIndex, p),
               d >= 0 && d <= 5 ? dirs[d] : "?", (int)vpi_get(vpiSize, p), vpi_get(vpiScalar, p) ? "scalar" : "vector");
        vpiHandle lo = vpi_handle(vpiLowConn, p), hi = vpi_handle(vpiHighConn, p);
        printf(" low=%s high=%s\n", lo ? vpi_get_str(vpiFullName, lo) : "-", hi ? vpi_get_str(vpiFullName, hi) : "-");
    }
}

static PLI_INT32 start(p_cb_data d) {
    (void)d;
    vpiHandle top = vpi_handle_by_name("top", NULL), h, it;
    ports(vpi_handle_by_name("top.u", NULL));
    it = vpi_iterate(vpiNamedEvent, top);
    while (it && (h = vpi_scan(it))) {
        s_cb_data cb;
        s_vpi_time t;
        printf("event %s type %s\n", vpi_get_str(vpiFullName, h), vpi_get_str(vpiType, h));
        memset(&cb, 0, sizeof cb);
        t.type = vpiSimTime;
        cb.reason = cbValueChange;
        cb.cb_rtn = ev_cb;
        cb.obj = h;
        cb.time = &t;
        vpi_register_cb(&cb);
    }
    it = vpi_iterate(vpiInternalScope, top);
    while (it && (h = vpi_scan(it))) {
        int t = vpi_get(vpiType, h);
        printf("scope %s type %s", vpi_get_str(vpiFullName, h), vpi_get_str(vpiType, h));
        if (t == vpiFunction) printf(" functype %d", (int)vpi_get(vpiFuncType, h));
        printf("\n");
    }
    {
        static s_vpi_value fv;
        s_cb_data cb;
        memset(&cb, 0, sizeof cb);
        fv.format = vpiHexStrVal;
        cb.reason = cbForce;
        cb.cb_rtn = force_cb;
        cb.obj = vpi_handle_by_name("top.r", NULL);
        cb.value = &fv;
        vpi_register_cb(&cb);
        cb.reason = cbRelease;
        cb.obj = NULL;
        cb.value = NULL;
        vpi_register_cb(&cb);
    }
    return 0;
}

static void reg(void) {
    s_vpi_systf_data tf;
    s_cb_data cb;
    memset(&tf, 0, sizeof tf);
    tf.type = vpiSysTask;
    tf.tfname = "$vpi_probe";
    tf.calltf = probe;
    vpi_register_systf(&tf);
    tf.tfname = "$vpi_trigger";
    tf.calltf = trigger;
    vpi_register_systf(&tf);
    tf.tfname = "$vpi_force";
    tf.calltf = do_force;
    vpi_register_systf(&tf);
    memset(&cb, 0, sizeof cb);
    cb.reason = cbStartOfSimulation;
    cb.cb_rtn = start;
    vpi_register_cb(&cb);
}

void (*vlog_startup_routines[])(void) = {reg, 0};
