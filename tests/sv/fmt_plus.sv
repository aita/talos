// the + flag of %d, %f, %e and %g always prints a sign
module t;
  integer i; reg [7:0] u; reg signed [7:0] s; real r;
  initial begin
    i = 5; u = 7; s = -3; r = 2.5;
    $display("[%+d] [%+d] [%+d] [%+d]", i, -i, u, s);
    $display("[%+0d] [%+3d] [%+d] [%-+6d] [%+-6d]", u, u, 4'sd5, i, i);
    $display("[%+f] [%+e] [%+g] [%+.1f] [%+8.2f]", r, 1.5, 2.5, -1.5, r);
    $display("[%+05d]", u);
  end
endmodule
