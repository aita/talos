// Bind directives (IEEE 1800-2017 23.11): into every instance of a module,
// with parameters and implicit .name connections resolved in the target
// scope; into one instance by a path relative to the binding scope; and,
// from the compilation unit, into listed instances of a module. A module
// only instantiated by bind is not a top-level module.
module mon #(parameter int K = 1) (input logic clk, input logic [3:0] q, input logic [3:0] d);
  always @(posedge clk) $display("%m K=%0d q=%0d d=%0d", K, q, d);
endmodule
module chk (input logic [3:0] q);
  initial #12 $display("%m q=%0d", q);
endmodule
module dut (input logic clk, input logic [3:0] d);
  logic [3:0] q = 0;
  always @(posedge clk) q <= d;
endmodule
module top;
  logic clk = 0;
  logic [3:0] d = 3;
  dut u_a (.clk, .d);
  dut u_b (.clk, .d(d + 4'd1));
  bind dut mon #(.K(2)) i_mon (.clk, .q, .d);
  bind u_b chk i_chk (.q);
  initial begin #5 clk = 1; #5 clk = 0; #5 clk = 1; #1 $finish; end
endmodule
bind dut : top.u_a chk i_chk2 (.q(q));
