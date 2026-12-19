// rejected: a specparam cannot be used in the value of a parameter (IEEE 1800-2017 6.20.5)
module top;
  specparam delay = 50;
  parameter p = delay + 2;
endmodule
