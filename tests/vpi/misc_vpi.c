/* Third C VPI test module: vpi_put_userdata / vpi_get_userdata,
 * vpi_get_systf_info, vpi_get_cb_info, vpi_remove_cb,
 * vpi_handle_by_multi_index, vpi_compare_objects, vpi_release_handle,
 * vpi_chk_error, vpi_get64, vpi_mcd_open / vpi_mcd_printf / vpi_mcd_name /
 * vpi_mcd_flush / vpi_mcd_close. Run by tests/run_vpi.sh on
 * tests/vpi/misc.v; compared with tests/vpi/misc.expect. */
#include <stdio.h>
#include <string.h>
#include <vpi_user.h>

/* IEEE 1800-2017 VPI routines that older vpi_user.h files do not declare */
vpiHandle vpi_handle_by_multi_index(vpiHandle obj, PLI_INT32 num_index, PLI_INT32 *index_array);
PLI_INT64 vpi_get64(PLI_INT32 property, vpiHandle object);
PLI_INT32 vpi_release_handle(vpiHandle object);
void vpi_get_cb_info(vpiHandle object, p_cb_data cb_data_p);

static vpiHandle misc_tf, cb_h;
static int tag_a = 1, tag_cb = 2;
static PLI_UINT32 chan;

static PLI_INT32 misc(PLI_BYTE8 *ud) {
    (void)ud;
    vpiHandle call = vpi_handle(vpiSysTfCall, NULL);
    vpiHandle args = vpi_iterate(vpiArgument, call);
    vpiHandle a = vpi_scan(args);
    s_vpi_value v;
    v.format = vpiIntVal;
    vpi_get_value(a, &v);
    vpi_free_object(args);
    int n = v.value.integer;
    /* user data belongs to the call site: set at the first call */
    void *u = vpi_get_userdata(call);
    vpi_printf("call %d: userdata %s\n", n, u == NULL ? "unset" : u == &tag_a ? "tag_a" : "other");
    if (u == NULL)
        vpi_printf("  put_userdata %d\n", (int)vpi_put_userdata(call, &tag_a));
    if (n == 0) {
        s_vpi_systf_data d;
        memset(&d, 0, sizeof d);
        vpi_get_systf_info(misc_tf, &d);
        vpi_printf("systf %s type %s\n", d.tfname, d.type == vpiSysTask ? "task" : "function");
        memset(&d, 0, sizeof d);
        vpi_get_systf_info(call, &d);
        vpi_printf("systf of the call %s calltf %s\n", d.tfname, d.calltf == misc ? "ok" : "wrong");
    }
    if (n == 1) {
        int idx[2] = {2, 3};
        vpiHandle mem = vpi_handle_by_name("top.mem2", NULL);
        vpiHandle e = vpi_handle_by_multi_index(mem, 2, idx);
        vpi_get_value(e, &v);
        vpi_printf("mem2[2][3] = %d size %d\n", v.value.integer, (int)vpi_get64(vpiSize, e));
        idx[0] = 0;
        idx[1] = 1;
        e = vpi_handle_by_multi_index(mem, 2, idx);
        vpi_get_value(e, &v);
        vpi_printf("mem2[0][1] = %d\n", v.value.integer);
        vpiHandle s1 = vpi_handle_by_name("top.sig", NULL);
        vpiHandle s2 = vpi_handle_by_name("top.sig", NULL);
        vpi_printf("compare same %d other %d\n", (int)vpi_compare_objects(s1, s2), (int)vpi_compare_objects(s1, mem));
        vpi_printf("get64 size of sig %d\n", (int)vpi_get64(vpiSize, s1));
        vpi_printf("release %d\n", (int)vpi_release_handle(s2));
    }
    if (n == 2) {
        s_vpi_error_info info;
        vpi_printf("no error: %d\n", (int)vpi_chk_error(&info));
        v.format = vpiStrengthVal;
        vpi_get_value(misc_tf, &v);
        int lvl = vpi_chk_error(&info);
        vpi_printf("error after a bad vpi_get_value: %s\n", lvl == vpiError ? "vpiError" : lvl ? "other" : "none");
        vpi_printf("cleared: %d\n", (int)vpi_chk_error(NULL));
    }
    return 0;
}

static PLI_INT32 sig_cb(p_cb_data d) {
    vpi_printf("sig changed to %d\n", d->value->value.integer);
    return 0;
}

static PLI_INT32 unwatch(PLI_BYTE8 *ud) {
    (void)ud;
    s_cb_data d;
    memset(&d, 0, sizeof d);
    vpi_get_cb_info(cb_h, &d);
    vpi_printf("cb info: %s rtn %s user_data %s obj %s\n", d.reason == cbValueChange ? "cbValueChange" : "?",
               d.cb_rtn == sig_cb ? "ok" : "wrong", d.user_data == (PLI_BYTE8 *)&tag_cb ? "ok" : "wrong",
               d.obj && vpi_compare_objects(d.obj, vpi_handle_by_name("top.sig", NULL)) ? "sig" : "?");
    vpi_printf("remove_cb %d\n", (int)vpi_remove_cb(cb_h));
    return 0;
}

static PLI_INT32 files(PLI_BYTE8 *ud) {
    (void)ud;
    chan = vpi_mcd_open("tests/vpi/misc_vpi.dat");
    vpi_printf("mcd_open: one channel %d, not stdout %d\n", chan != 0 && (chan & (chan - 1)) == 0, chan != 1);
    vpi_printf("mcd_name %s, stdout %s\n", vpi_mcd_name(chan), vpi_mcd_name(1));
    vpi_mcd_printf(chan, "first line %d\n", 1);
    vpi_mcd_printf(chan | 1, "to the file and stdout\n");
    vpi_mcd_flush(chan);
    PLI_UINT32 r1 = vpi_mcd_close(chan);
    PLI_UINT32 r2 = vpi_mcd_close(chan);
    vpi_printf("mcd_close %d, again: unclosed %d\n", (int)r1, (int)(r2 == chan));
    vpi_printf("closed: name %s\n", vpi_mcd_name(chan) ? "set" : "null");
    return 0;
}

static PLI_INT32 start(p_cb_data d) {
    (void)d;
    static s_vpi_time t = {vpiSuppressTime, 0, 0, 0};
    static s_vpi_value v = {vpiIntVal, {0}};
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbValueChange;
    cb.cb_rtn = sig_cb;
    cb.obj = vpi_handle_by_name("top.sig", NULL);
    cb.time = &t;
    cb.value = &v;
    cb.user_data = (PLI_BYTE8 *)&tag_cb;
    cb_h = vpi_register_cb(&cb);
    return 0;
}

static void reg(void) {
    s_vpi_systf_data tf;
    memset(&tf, 0, sizeof tf);
    tf.type = vpiSysTask;
    tf.tfname = "$vpi_misc";
    tf.calltf = misc;
    misc_tf = vpi_register_systf(&tf);
    tf.tfname = "$vpi_unwatch";
    tf.calltf = unwatch;
    vpi_register_systf(&tf);
    tf.tfname = "$vpi_files";
    tf.calltf = files;
    vpi_register_systf(&tf);
    s_cb_data cb;
    memset(&cb, 0, sizeof cb);
    cb.reason = cbStartOfSimulation;
    cb.cb_rtn = start;
    vpi_register_cb(&cb);
}

void (*vlog_startup_routines[])(void) = {reg, 0};
