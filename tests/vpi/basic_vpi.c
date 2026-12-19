/* C VPI test module: system task / function registration, handles,
 * iteration, get/put value, callbacks. Run by tests/run_vpi.sh on talos
 * and on vvp; the outputs are compared. */
#include <stdio.h>
#include <string.h>
#include <vpi_user.h>

static int edges = 0, rw_seen = 0, ro_seen = 0;

static const char *kind(PLI_INT32 t) {
    switch (t) {
    case vpiModule: return "module";
    case vpiNet: return "net";
    case vpiReg: return "reg";
    case vpiIntegerVar: return "integer";
    case vpiParameter: return "param";
    case vpiMemory: case vpiRegArray: return "array";
    case vpiGenScope: return "genscope";
    case vpiConstant: return "const";
    case vpiMemoryWord: return "word";
    default: return "other";
    }
}

static void walk(vpiHandle scope, int depth, int values) {
    static const int types[] = {vpiNet, vpiReg, vpiIntegerVar, vpiParameter, vpiMemory, 0};
    s_vpi_value v;
    for (int k = 0; types[k]; k++) {
        vpiHandle it = vpi_iterate(types[k], scope);
        vpiHandle h;
        if (!it) continue;
        while ((h = vpi_scan(it))) {
            int t = vpi_get(vpiType, h);
            if (t == vpiRegArray) t = vpiMemory;
            if (t != types[k]) continue;
            /* genvars are parameters in Icarus: skip them */
            if (t == vpiParameter && vpi_get(vpiType, scope) != vpiModule) continue;
            printf("%*s%s %s", depth * 2, "", kind(t), vpi_get_str(vpiFullName, h));
            if (t != vpiParameter) printf(" size=%d", (int)vpi_get(vpiSize, h));
            if (t == vpiMemory) {
                vpiHandle w = vpi_handle_by_index(h, 2);
                v.format = vpiIntVal;
                vpi_get_value(w, &v);
                printf(" [2]=%s:%d", vpi_get_str(vpiName, w), (int)v.value.integer);
            } else if (values) {
                v.format = vpiBinStrVal;
                vpi_get_value(h, &v);
                printf(" val=%s", v.value.str);
            }
            printf("\n");
        }
    }
    vpiHandle it = vpi_iterate(vpiInternalScope, scope);
    if (!it) it = vpi_iterate(vpiModule, scope);
    vpiHandle h;
    if (it)
        while ((h = vpi_scan(it))) {
            int t = vpi_get(vpiType, h);
            printf("%*s%s %s", depth * 2, "", kind(t), vpi_get_str(vpiFullName, h));
            if (t == vpiModule) printf(" def=%s", vpi_get_str(vpiDefName, h));
            printf("\n");
            walk(h, depth + 1, values);
        }
}

static PLI_INT32 hello_calltf(PLI_BYTE8 *ud) {
    vpiHandle call = vpi_handle(vpiSysTfCall, NULL);
    vpiHandle it = vpi_iterate(vpiArgument, call), a;
    s_vpi_time t = {vpiSimTime};
    vpi_get_time(NULL, &t);
    vpi_printf("%s at %u:", ud, t.low);
    while (it && (a = vpi_scan(it))) {
        s_vpi_value v;
        int ty = vpi_get(vpiType, a);
        if (ty == vpiConstant && vpi_get(vpiConstType, a) == vpiStringConst) {
            v.format = vpiStringVal;
            vpi_get_value(a, &v);
            vpi_printf(" \"%s\"", v.value.str);
        } else {
            v.format = vpiDecStrVal;
            vpi_get_value(a, &v);
            vpi_printf(" %s=%s", ty == vpiConstant ? "const" : vpi_get_str(vpiName, a), v.value.str);
        }
    }
    vpi_printf("\n");
    return 0;
}

static PLI_INT32 myadd_sizetf(PLI_BYTE8 *ud) { (void)ud; return 32; }

static PLI_INT32 myadd_calltf(PLI_BYTE8 *ud) {
    (void)ud;
    vpiHandle call = vpi_handle(vpiSysTfCall, NULL);
    vpiHandle it = vpi_iterate(vpiArgument, call), a;
    int sum = 0;
    while ((a = vpi_scan(it))) {
        s_vpi_value v = {vpiIntVal};
        vpi_get_value(a, &v);
        sum += v.value.integer;
    }
    s_vpi_value r;
    r.format = vpiIntVal;
    r.value.integer = sum;
    vpi_put_value(call, &r, NULL, vpiNoDelay);
    return 0;
}

static PLI_INT32 setval_calltf(PLI_BYTE8 *ud) {
    (void)ud;
    vpiHandle call = vpi_handle(vpiSysTfCall, NULL);
    vpiHandle it = vpi_iterate(vpiArgument, call);
    vpiHandle target = vpi_scan(it), val = vpi_scan(it);
    vpi_free_object(it);
    s_vpi_value v = {vpiVectorVal};
    vpi_get_value(val, &v);
    vpi_put_value(target, &v, NULL, vpiNoDelay);
    return 0;
}

static PLI_INT32 on_clk(p_cb_data cb) {
    if (cb->value->value.scalar == vpi1) edges++;
    return 0;
}

static PLI_INT32 on_ro(p_cb_data cb) {
    (void)cb;
    ro_seen++;
    return 0;
}

static PLI_INT32 on_rw(p_cb_data cb) {
    (void)cb;
    rw_seen++;
    vpiHandle c = vpi_handle_by_name("top.count", NULL);
    s_vpi_value v = {vpiIntVal};
    vpi_get_value(c, &v);
    printf("rw at %u count=%d\n", cb->time->low, (int)v.value.integer);
    /* deposit into poke with an inertial delay of 3 */
    vpiHandle p = vpi_handle_by_name("top.poke", NULL);
    s_vpi_value nv;
    nv.format = vpiHexStrVal;
    nv.value.str = "c3";
    s_vpi_time t = {vpiSimTime, 0, 3};
    vpi_put_value(p, &nv, &t, vpiInertialDelay);
    s_cb_data ro = {cbReadOnlySynch, on_ro, NULL, &t};
    vpi_register_cb(&ro);
    return 0;
}

static PLI_INT32 on_delay(p_cb_data cb) {
    vpiHandle c = vpi_handle_by_name("count", vpi_handle_by_name("top", NULL));
    s_vpi_value v = {vpiHexStrVal};
    vpi_get_value(c, &v);
    printf("delay cb at %u: count=%s\n", cb->time->low, v.value.str);
    walk(vpi_handle_by_name("top", NULL), 1, 1);
    s_vpi_time t = {vpiSimTime, 0, 0};
    s_cb_data rw = {cbReadWriteSynch, on_rw, NULL, &t};
    vpi_register_cb(&rw);
    /* memory word write */
    vpiHandle m = vpi_handle_by_name("top.mem[2]", NULL);
    s_vpi_value mv = {vpiIntVal};
    mv.value.integer = 77;
    vpi_put_value(m, &mv, NULL, vpiNoDelay);
    return 0;
}

static PLI_INT32 start(p_cb_data cb) {
    (void)cb;
    s_vpi_vlog_info info;
    vpi_get_vlog_info(&info);
    printf("start of simulation\n");
    vpiHandle it = vpi_iterate(vpiModule, NULL), top;
    while ((top = vpi_scan(it))) {
        printf("top %s def=%s\n", vpi_get_str(vpiName, top), vpi_get_str(vpiDefName, top));
        walk(top, 1, 0);
    }
    vpiHandle clk = vpi_handle_by_name("top.clk", NULL);
    static s_vpi_time t = {vpiSuppressTime};
    static s_vpi_value v = {vpiScalarVal};
    s_cb_data vc = {cbValueChange, on_clk, clk, &t, &v};
    vpi_register_cb(&vc);
    s_vpi_time d = {vpiSimTime, 0, 23};
    s_cb_data ad = {cbAfterDelay, on_delay, NULL, &d};
    vpi_register_cb(&ad);
    vpiHandle sz = vpi_handle_by_name("top.u0.q", NULL);
    vpiHandle l = vpi_handle(vpiLeftRange, sz), r = vpi_handle(vpiRightRange, sz);
    s_vpi_value lv = {vpiIntVal}, rv = {vpiIntVal};
    vpi_get_value(l, &lv);
    vpi_get_value(r, &rv);
    printf("u0.q range [%d:%d] param W=", (int)lv.value.integer, (int)rv.value.integer);
    s_vpi_value pv = {vpiIntVal};
    vpi_get_value(vpi_handle_by_name("top.u0.W", NULL), &pv);
    printf("%d bit2=%s\n", (int)pv.value.integer, vpi_get_str(vpiFullName, vpi_handle_by_index(vpi_handle_by_name("top.count", NULL), 2)));
    return 0;
}

static PLI_INT32 end(p_cb_data cb) {
    (void)cb;
    printf("end of simulation: posedges=%d rw=%d ro=%d\n", edges, rw_seen, ro_seen);
    return 0;
}

static void reg(void) {
    s_vpi_systf_data tf = {vpiSysTask, 0, "$hello", hello_calltf, NULL, NULL, "hello"};
    vpi_register_systf(&tf);
    s_vpi_systf_data f = {vpiSysFunc, vpiSizedFunc, "$myadd", myadd_calltf, NULL, myadd_sizetf, NULL};
    vpi_register_systf(&f);
    s_vpi_systf_data s = {vpiSysTask, 0, "$setval", setval_calltf, NULL, NULL, NULL};
    vpi_register_systf(&s);
    s_cb_data cb = {cbStartOfSimulation, start};
    vpi_register_cb(&cb);
    s_cb_data e = {cbEndOfSimulation, end};
    vpi_register_cb(&e);
}

void (*vlog_startup_routines[])(void) = {reg, 0};
