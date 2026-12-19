// min:typ:max expressions in defparams, parameter declarations and
// overrides, parenthesized primaries, delays and timing check limits
// (the typical value by default).
module M;
  parameter P = 0;
  parameter Q = 4:5:6;
endmodule

module top;
  M i_m();
  M #(.P((7:8:9))) j_m();
  defparam i_m.P = 1:2:3;
  wire a, b, c;
  reg n;  // a notifier is a variable (IEEE 1800-2017 31.6)
  reg r = 0;
  integer x;
  assign #(1:2:3) a = r;
  specify
    $setup(posedge b, negedge c &&& r, 0:1:2, n);
    $hold(posedge b &&& r, negedge c, (0:1:2), n);
  endspecify
  initial begin
    x = (10:20:30) + 1;
    r = 1;
    #(1:3:5) $display("%0d %0d %0d %0d %0d %b @%0t", i_m.P, i_m.Q, j_m.P, j_m.Q, x, a, $time);
  end
endmodule

// timing check arguments: a &&& condition on the second event only
module tc;
  wire s1, s2, c1;
  reg n;
  specify
    $nochange(negedge s1, posedge s2 &&& c1, 10, 20, n);
    $width(posedge s1 &&& c1, 0:0:0);
  endspecify
endmodule
