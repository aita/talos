// Tagged unions and pattern matching in static processes (compiled by the
// JIT where it can): case matches with guards in a clocked process, if
// matches in always_comb, member reads.
module top;
  typedef union tagged packed {
    struct packed { bit [4:0] reg1, reg2, regd; } Add;
    union tagged packed {
      bit [9:0] JmpU;
      struct packed { bit [1:0] cc; bit [9:0] addr; } JmpC;
    } Jmp;
  } Instr;
  typedef union tagged { void Invalid; logic [7:0] Valid; } VB;
  logic clk = 0;
  Instr ins;
  logic [9:0] pc = 0;
  logic [7:0] acc = 0;
  VB vb;
  logic [7:0] vv;
  always_comb begin
    vv = 8'hff;
    if (vb matches tagged Valid .x &&& x > 3) vv = x;
  end
  always @(posedge clk) begin
    case (ins) matches
      tagged Add '{.a, .b, .d} &&& (d != 0): acc <= acc + a + b + d;
      tagged Add .*: acc <= 0;
      tagged Jmp (tagged JmpU .t): pc <= pc + t;
      tagged Jmp (tagged JmpC '{2'b11, .t}): pc <= t;
      default: pc <= pc + 1;
    endcase
  end
  always @(posedge clk) if (ins matches tagged Add .x) $display("t=%0t add %0d %0d %0d", $time, x.reg1, ins.Add.reg2, x.regd);
  initial begin
    vb = tagged Invalid;
    for (int i = 0; i < 12; i++) begin
      case (i % 5)
        0: ins = tagged Add '{i[4:0], 5'd2, 5'(i)};
        1: ins = tagged Jmp (tagged JmpU 10'(i * 3));
        2: ins = tagged Jmp (tagged JmpC '{2'b11, 10'(i + 100)});
        3: ins = tagged Jmp (tagged JmpC '{2'b01, 10'(i)});
        4: ins = tagged Add '{5'd1, 5'd1, 5'd0};
      endcase
      vb = (i % 3 == 0) ? tagged Invalid : tagged Valid 8'(i);
      #1 clk = 1; #1 clk = 0;
      $display("i=%0d pc=%0d acc=%0d vv=%h", i, pc, acc, vv);
    end
  end
endmodule
