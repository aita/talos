// A parenthesized size expression in a cast: (N+1)'(x) (IEEE 1800-2017 6.24.1)
// and a cast as a parameter override value: .P(int'(x)), #(int'(x)).
module sub #(parameter int P = 0, parameter int Q = 0) ();
  initial #1 $display("%m P=%0d Q=%0d", P, Q);
endmodule
module t;
  localparam int W = 3;
  localparam bit [7:0] B = 8'hf5;
  logic [15:0] a = 16'hffff;
  logic [7:0] y;
  sub #(.P(int'(B)), .Q(int'(W) + 1)) u0 ();
  sub #(int'(B[3:0]), 2) u1 ();
  initial begin
    y = (W+1)'(a);
    $display("%h %h %0d", y, (W*2)'(a), $bits((W+2)'(a)));
    $display("%h", (2*W)'(B) + 1'b1);
  end
endmodule
