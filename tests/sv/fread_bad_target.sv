// $fread's first argument must be an integral variable or memory
// (IEEE 1800-2017 21.3.4.4): a real is rejected at elaboration.
module top;
  real rval;
  integer res;
  initial res = $fread(rval, 1);
endmodule
