/* C VPI test module for tests/vpi/stmt.sv: processes (vpiProcess),
 * statements (vpiStmt, vpiElseStmt, vpiParent), statement callbacks
 * (cbStmt) and cbError. Compared with tests/vpi/stmt.expect (Icarus does
 * not expose statements). */
#include <stdio.h>
#include <string.h>
#include <vpi_user.h>

#define vpiProcess_ 99
#define vpiStmt_ 104
#define vpiElseStmt_ 73
#define vpiAlwaysType_ 624
#define vpiBlocking_ 41

static const char *sname(int t) {
    switch (t) {
    case 1: return "vpiAlways";
    case 24: return "vpiInitial";
    case 3: return "vpiAssignment";
    case 4: return "vpiBegin";
    case 33: return "vpiNamedBegin";
    case 11: return "vpiDelayControl";
    case 13: return "vpiEventControl";
    case 22: return "vpiIf";
    case 23: return "vpiIfElse";
    case 51: return "vpiRepeat";
    case 57: return "vpiSysTaskCall";
    case 60: return "vpiTaskCall";
    case 38: return "vpiNullStmt";
    default: return "other";
    }
}

static void tree(vpiHandle s, int depth) {
    vpiHandle it, c;
    int t = vpi_get(vpiType, s);
    printf("%*s%s line %d", 2 * depth, "", sname(t), vpi_get(vpiLineNo, s));
    if (t == 3) printf(" blocking %d", vpi_get(vpiBlocking_, s));
    printf("\n");
    if (t == 4 || t == 33) {
        it = vpi_iterate(vpiStmt_, s);
        while (it && (c = vpi_scan(it))) {
            if (!vpi_compare_objects(vpi_handle(vpiParent, c), s)) printf("bad parent\n");
            tree(c, depth + 1);
        }
    } else {
        if ((c = vpi_handle(vpiStmt_, s))) tree(c, depth + 1);
        if ((c = vpi_handle(vpiElseStmt_, s))) {
            printf("%*selse:\n", 2 * depth, "");
            tree(c, depth + 1);
        }
    }
}

static vpiHandle cbs[8];
static int ncb;

static PLI_INT32 on_stmt(p_cb_data cb) {
    s_vpi_value v;
    vpiHandle x = vpi_handle_by_name("top.x", NULL), y = vpi_handle_by_name("top.y", NULL);
    int a, b;
    v.format = vpiIntVal;
    vpi_get_value(x, &v);
    a = v.value.integer;
    vpi_get_value(y, &v);
    b = v.value.integer;
    printf("cbStmt %s: %s line %d at %u: x %d y %d\n", cb->user_data, sname(vpi_get(vpiType, cb->obj)), vpi_get(vpiLineNo, cb->obj), cb->time->low, a, b);
    return 0;
}

static PLI_INT32 on_err(p_cb_data cb) {
    s_vpi_error_info e;
    (void)cb;
    if (vpi_chk_error(&e)) printf("cbError: level %d\n", e.level);
    return 0;
}

static void watch(vpiHandle s, const char *tag) {
    s_cb_data cb;
    static s_vpi_time t = {vpiSimTime, 0, 0, 0};
    memset(&cb, 0, sizeof cb);
    cb.reason = cbStmt;
    cb.cb_rtn = on_stmt;
    cb.obj = s;
    cb.time = &t;
    cb.user_data = (PLI_BYTE8 *)tag;
    cbs[ncb++] = vpi_register_cb(&cb);
}

static PLI_INT32 stmt_show(PLI_BYTE8 *ud) {
    vpiHandle top = vpi_handle_by_name("top", NULL), it, p, s, blk, c;
    vpiHandle procs[4];
    int n = 0;
    s_cb_data cb;
    (void)ud;
    it = vpi_iterate(vpiProcess_, top);
    while (it && (p = vpi_scan(it))) {
        printf("process %s line %d always type %d, scope %s\n", sname(vpi_get(vpiType, p)), vpi_get(vpiLineNo, p), vpi_get(vpiAlwaysType_, p), vpi_get_str(vpiName, vpi_handle(vpiScope, p)));
        if (n < 4) procs[n++] = p;
        tree(vpi_handle(vpiStmt_, p), 1);
    }
    printf("task bump:\n");
    tree(vpi_handle(vpiStmt_, vpi_handle_by_name("top.bump", NULL)), 1);
    /* the assignment and the if of the clocked process */
    blk = vpi_handle(vpiStmt_, procs[1]);
    it = vpi_iterate(vpiStmt_, blk);
    watch(vpi_scan(it), "x=x+1");
    s = vpi_scan(it);
    watch(vpi_handle(vpiElseStmt_, s), "else");
    vpi_free_object(it);
    /* the delay control and the task call of the initial block */
    it = vpi_iterate(vpiStmt_, vpi_handle(vpiStmt_, procs[2]));
    vpi_scan(it);
    vpi_scan(it);
    watch(vpi_scan(it), "#12");
    watch(vpi_scan(it), "bump");
    vpi_free_object(it);
    /* the assignment in the task */
    it = vpi_iterate(vpiStmt_, vpi_handle(vpiStmt_, vpi_handle_by_name("top.bump", NULL)));
    vpi_scan(it);
    watch(vpi_scan(it), "y+=100");
    vpi_free_object(it);
    /* cbError: a VPI routine error */
    memset(&cb, 0, sizeof cb);
    cb.reason = cbError;
    cb.cb_rtn = on_err;
    vpi_register_cb(&cb);
    c = vpi_handle_by_index(top, 3);
    printf("by index on a module: %s\n", c ? "found" : "null");
    vpi_get_value(top, &(s_vpi_value){vpiIntVal});
    return 0;
}

static PLI_INT32 stmt_off(PLI_BYTE8 *ud) {
    int i;
    (void)ud;
    for (i = 0; i < ncb; i++) vpi_remove_cb(cbs[i]);
    printf("callbacks removed\n");
    return 0;
}

static void reg(void) {
    s_vpi_systf_data tf;
    memset(&tf, 0, sizeof tf);
    tf.type = vpiSysTask;
    tf.tfname = "$stmt_show";
    tf.calltf = stmt_show;
    vpi_register_systf(&tf);
    tf.tfname = "$stmt_off";
    tf.calltf = stmt_off;
    vpi_register_systf(&tf);
}

void (*vlog_startup_routines[])(void) = {reg, 0};
