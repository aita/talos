// variables, always_ff sampling, free variables, functions, generate, bind
module dut(input bit clk, input logic [7:0] d);
  logic [7:0] q;
  always_ff @(posedge clk) q <= d;
endmodule
checker track(logic [7:0] i, o, event c, int LAT = 1);
  default clocking @c; endclocking
  function automatic logic [7:0] inc(logic [7:0] x); return x + 1; endfunction
  logic [7:0] h [4];
  logic [7:0] nx;
  int total = 0;
  always_ff @c begin
    automatic int t;
    h[0] <= i;
    for (int k = 1; k < 4; k++) h[k] <= h[k-1];
    t = total + 1;
    total <= t;
  end
  assign nx = inc(o);
  bit started = 0;
  always_ff @c started <= 1;
  if (LAT == 1) begin : one
    a: assert property (started |-> o == $past(i)) else $display("%0t bad o=%h", $time, o);
  end else begin : more
    a: assert property (o == $past(i, LAT)) else $display("bad");
  end
  final $display("%m total=%0d h0=%h h3=%h nx=%h", total, h[0], h[3], nx);
endchecker
checker fv(event c, logic [3:0] mem[4]);
  rand const bit [1:0] idx;
  rand bit [1:0] vary;
  bit [1:0] first; bit init = 0; bit moved = 0; bit cm = 0;
  bit [1:0] f2;
  always_ff @c begin
    init <= 1;
    if (!init) begin first <= idx; f2 <= vary; end
    else begin if (first != idx) cm <= 1; if (f2 != vary) moved <= 1; end
  end
  a: assert property (@c mem[idx] < 8);
  final $display("const changed=%0d vary moved=%0d", cm, moved);
endchecker
checker bounded(sequence s, untyped hi, event c);
  p: assert property (@c s |-> ##[1:hi] 1);
  initial $display("hi unbounded=%0d", $isunbounded(hi));
endchecker
bind dut track t(d, q, posedge clk);
module top;
  bit clk; logic [7:0] d = 1;
  logic [3:0] mem [4] = '{1,2,3,4};
  always #5 clk = ~clk;
  dut u(clk, d);
  fv f(posedge clk, mem);
  bounded b1(d[0] ##1 d[1], $, posedge clk);
  bounded b2(d[0], 3, posedge clk);
  always @(negedge clk) d <= d * 3;
  initial #203 $finish;
endmodule
