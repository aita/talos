// statement, toggle and FSM state coverage through $coverage_get_max,
// $coverage_get and $coverage_control with scope arguments (IEEE 1800-2017
// 40.3); asking for these coverage types enables code coverage
`define G(t, d, s) $coverage_get(t, d, s), $coverage_get_max(t, d, s)
module fsm(input logic clk, input logic go);
  typedef enum logic [1:0] {IDLE, RUN, DONE, ERR} st_t;
  st_t st, nx;
  always_comb begin
    nx = st;
    case (st)
      IDLE: if (go) nx = RUN;
      RUN: nx = DONE;
      DONE: nx = IDLE;
      ERR: nx = IDLE;
    endcase
  end
  always_ff @(posedge clk) st <= nx;
  initial st = IDLE;
endmodule

module cnt(input logic clk);
  logic [2:0] c = 0;
  always @(posedge clk)
    case (c)
      0: c <= 1;
      1: c <= 2;
      2: c <= 0;
    endcase
endmodule

module top;
  logic clk = 0, go = 0;
  fsm u1(clk, go);
  cnt u2(clk);
  int r;
  task tick;
    #1 clk = 1;
    #1 clk = 0;
  endtask
  initial begin
    // FSM states: st of u1 (its enum), c of u2 (the case labels)
    $display("fsm max %0d", $coverage_get_max(`SV_COV_FSM_STATE, `SV_COV_HIER, $root));
    $display("fsm u1 max %0d", $coverage_get_max(`SV_COV_FSM_STATE, `SV_COV_MODULE, u1));
    $display("fsm cnt max %0d", $coverage_get_max(`SV_COV_FSM_STATE, `SV_COV_MODULE, "cnt"));
    tick;
    go = 1;
    tick;
    tick;
    $display("fsm u1 %0d/%0d", `G(`SV_COV_FSM_STATE, `SV_COV_MODULE, u1));
    $display("fsm cnt %0d/%0d", `G(`SV_COV_FSM_STATE, `SV_COV_MODULE, "cnt"));
    // toggle: clk and go of top (1 bit each), ports and state of u1
    $display("toggle top %0d/%0d", `G(`SV_COV_TOGGLE, `SV_COV_MODULE, top));
    $display("toggle u2.c %0d/%0d", `G(`SV_COV_TOGGLE, `SV_COV_MODULE, "top.u2"));
    r = $coverage_control(`SV_COV_STOP, `SV_COV_TOGGLE, `SV_COV_MODULE, top);
    go = 0;
    $display("toggle top stopped %0d/%0d", `G(`SV_COV_TOGGLE, `SV_COV_MODULE, top));
    r = $coverage_control(`SV_COV_RESET, `SV_COV_TOGGLE, `SV_COV_HIER, top);
    $display("toggle reset %0d", $coverage_get(`SV_COV_TOGGLE, `SV_COV_HIER, top));
    // statements: the counter's always statement and its case items
    $display("stmt cnt %0d/%0d", `G(`SV_COV_STATEMENT, `SV_COV_MODULE, "cnt"));
    r = $coverage_control(`SV_COV_CHECK, `SV_COV_STATEMENT, `SV_COV_HIER, $root);
    $display("check %0d", r);
    r = $coverage_control(`SV_COV_CHECK, `SV_COV_FSM_STATE, `SV_COV_HIER, $root);
    $display("check fsm %0d", r);
    r = $coverage_control(`SV_COV_RESET, `SV_COV_STATEMENT, `SV_COV_MODULE, "cnt");
    $display("stmt cnt reset %0d", $coverage_get(`SV_COV_STATEMENT, `SV_COV_MODULE, "cnt"));
    r = $coverage_control(`SV_COV_STOP, `SV_COV_STATEMENT, `SV_COV_MODULE, "cnt");
    tick;
    $display("stmt cnt stopped %0d", $coverage_get(`SV_COV_STATEMENT, `SV_COV_MODULE, "cnt"));
    r = $coverage_control(`SV_COV_START, `SV_COV_STATEMENT, `SV_COV_MODULE, "cnt");
    tick;
    $display("stmt cnt started %0d", $coverage_get(`SV_COV_STATEMENT, `SV_COV_MODULE, "cnt"));
    $display("bad scope %0d", $coverage_get(`SV_COV_STATEMENT, `SV_COV_MODULE, "nosuch"));
    $display("bad def %0d", $coverage_get(`SV_COV_STATEMENT, 5, $root));
  end
endmodule
