// math functions (20.8.2), $countbits (20.9), $bitstoshortreal /
// $shortrealtobits (20.5), $isunbounded (20.6.3)
module top #(parameter int UNB = $, parameter int B = 5);
  logic [11:0] v = 12'b10xz_01zx_1100;
  real r;
  shortreal s;
  initial begin
    $display("%.6f %.6f %.6f", $atan2(1.0, 2.0), $hypot(3.0, 4.0), $atan(1.0));
    $display("%.6f %.6f %.6f", $asin(0.5), $acos(0.5), $tanh(0.5));
    $display("%.6f %.6f %.6f", $sinh(1), $cosh(1), $asinh(1.0));
    $display("%.6f %.6f", $acosh(2.0), $atanh(0.5));
    $display("%0d %0d %0d %0d", $countbits(v, '1), $countbits(v, '0), $countbits(v, 'x, 'z), $countbits(v, 1'b1, 1'bx));
    $display("%h", $shortrealtobits(1.5));
    s = $bitstoshortreal(32'h40490fdb);
    r = s;
    $display("%.5f", r);
    $display("%0d %0d %0d", $isunbounded(UNB), $isunbounded(B), UNB);
  end
endmodule
