// rejected: a defparam of a bit of a parameter (IEEE 1800-2017 23.10.1)
module top;
  parameter [3:0] P = 4'b1100;
  defparam P[0] = 1;
endmodule
