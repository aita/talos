// %g picks %e or %f by the exponent after rounding to the precision
// (999.75 with %.3g is 1e+03, not 1000), and keeps the sign of -0.0
module top;
  real r, m;
  initial begin
    r = 999.75;
    $display("%12.3g|%g|%.3g|%.2g", r, r, r, r);
    r = 999.5;
    $display("%.3g|%.1g|%.1g|%.4g", r, 9.6, 0.96, 99999.5);
    r = 0.000099995;
    $display("%.4g|%g", r, r);
    m = -3.0;
    r = 0.0 * m;
    $display("%g %0.3g %f", r, r, r);
    $display("%g %g %g", 0.0, 1e-5, 123456789.0);
  end
endmodule
