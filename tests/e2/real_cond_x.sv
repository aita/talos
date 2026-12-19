// ?: with an unknown condition and real operands that differ gives 0.0
// (IEEE 1364-2005 5.1.13)
module top;
  reg c;
  real a, b;
  initial begin
    a = 1e10;
    b = 0.5;
    $display("%f %f", c ? a : b, c ? 2.5 : 1.0);
    a = (-(0 ? a : (-a))) * (b + (b * (c ? b : 3.0)));
    $display("%.2e", a);
    c = 1;
    $display("%f", c ? a : b);
  end
endmodule
