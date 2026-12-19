// A real value changing between 0.0 and -0.0 is not a value change (the
// values compare equal): no update event, so feedback through a negation
// settles; the sign of zero is still stored
module test;
  real a, b, c, d;
  assign a = -a;
  always @* b = -b;
  assign c = -d;
  integer n = 0;
  always @(c) n = n + 1;
  initial begin
    d = 1.0;
    #1 d = 0.0;
    #1 d = -0.0;
    #1 d = 0.0;
    #1 $display("%f %f %f %0d %f", a, b, c, n, 1.0 / c);
    d = -0.0;
    #1 $display("%f %0d", 1.0 / c, n);
    $finish;
  end
endmodule
