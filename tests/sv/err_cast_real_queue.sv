// rejected: a queue is not an operand of a cast to real (IEEE 1800-2017 6.24.1, 6.24.3)
module top;
  real r;
  real q[$];
  initial r = real'(q);
endmodule
