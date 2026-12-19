// rejected: an elaboration $fatal (IEEE 1800-2017 20.11); its first
// argument is the finish number
module top;
  localparam int N = 0;
  if (N == 0) $fatal(1, "N is %0d", N);
endmodule
