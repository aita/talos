module leaf #(parameter W = 4, parameter [7:0] INIT = 8'h11) (output [W-1:0] o);
  assign o = INIT[W-1:0];
endmodule
module mid;
  parameter DEPTH = 2;
  leaf l1(), l2();
  defparam l2.W = 6;
  genvar i;
  generate
    for (i = 0; i < DEPTH; i = i + 1) begin : g
      leaf #(.W(3)) u();
    end
    if (DEPTH > 1) begin : big
      leaf u();
    end
  endgenerate
endmodule
module t;
  localparam K = 5;
  mid m1();
  mid m2();
  defparam m1.DEPTH = 3, m1.l1.W = K + 2;
  defparam m1.g[1].u.W = 2;
  defparam m1.g[2].u.INIT = 8'hf0;
  defparam t.m2.big.u.INIT = 8'h42;
  defparam m2.l1.INIT = 8'hab;
  initial #1 begin
    $display("m1: DEPTH=%0d l1.W=%0d l1=%b l2=%b", m1.DEPTH, m1.l1.W, m1.l1.o, m1.l2.o);
    $display("m1.g: %b %b %b big=%b", m1.g[0].u.o, m1.g[1].u.o, m1.g[2].u.o, m1.big.u.o);
    $display("m2: DEPTH=%0d l1=%b l2=%b g=%b %b big=%b", m2.DEPTH, m2.l1.o, m2.l2.o, m2.g[0].u.o, m2.g[1].u.o, m2.big.u.o);
  end
endmodule
