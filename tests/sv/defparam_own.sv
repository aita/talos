// A defparam naming a parameter of its own module by a simple name
// (IEEE 1800-2017 23.10.1), for header and body parameters; the new value
// is seen by the parameters declared after it and overrides the
// instance's parameter value assignment (23.10.3)
module sub #(parameter integer H = 1) ();
  parameter integer B = H * 3; // a local parameter (6.20.1)
  localparam integer S = H + B;
  defparam H = 10;
  initial $display("%m H=%0d B=%0d S=%0d", H, B, S);
endmodule

module test;
  parameter [7:0] P = 8'd1;
  parameter [7:0] Q = P + 8'd1;
  defparam P = 8'd5;
  sub u();
  sub #(.H(4)) v();
  initial $display("P=%0d Q=%0d", P, Q);
endmodule
