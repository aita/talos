// Tagged union member accesses and conditional expressions with pattern
// matching in static processes (compiled by the JIT, IEEE 1800-2017 11.9,
// 12.6.3); a member read with the wrong tag in such a process is the
// run-time error of the interpreter.
module top;
  typedef union tagged { void Invalid; int Valid; } VInt;
  typedef union tagged packed {
    struct packed { bit [3:0] a, b; } Pair;
    bit [7:0] One;
  } PU;
  VInt v;
  PU p;
  logic clk = 0;
  int r, s, c, q;
  always @(posedge clk) begin
    r <= (v matches tagged Valid .x &&& x > 2) ? x * 2 : -1;
    s <= v.Valid;
  end
  always_comb c = v matches tagged Valid .y ? y + 1 : 0;
  always_comb q = p matches tagged Pair '{.a, .b} ? a * 16 + b : (p.One + 1000);
  initial begin
    p = tagged One 8'd7;
    v = tagged Valid 5;
    #1 clk = 1;
    #1 clk = 0;
    $display("r=%0d s=%0d c=%0d q=%0d", r, s, c, q);
    v = tagged Valid 1;
    p = tagged Pair '{4'd3, 4'd9};
    #1 clk = 1;
    #1 clk = 0;
    $display("r=%0d s=%0d c=%0d q=%0d", r, s, c, q);
    v = tagged Invalid;
    #1 clk = 1;
    #1 $display("not reached");
  end
endmodule
