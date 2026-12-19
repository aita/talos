// x and z bits of an integral value count as 0 when it is converted to
// real (IEEE 1800-2017 6.12.2): in real formats of $display, assignments
// to real variables, $itor and mixed integer/real arithmetic
module top;
  reg [7:0] a;
  reg [15:0] w;
  reg [99:0] big;
  real r;
  initial begin
    a = 8'b0000_xx10;
    w = 16'hz0x5;
    big = {4'bx1x1, 96'd3};
    $display("%f %e %g %0.2f", a, a, 4'bz1z1, w);
    r = a;
    $display("%f", r);
    r = 4'bz1z1;
    $display("%f", r);
    r = $itor(a);
    $display("%f", r);
    r = a / 2.0 + w;
    $display("%f", r);
    r = big;
    $display("%e", r);
    $display("%f", 3'bxx0);
  end
endmodule
