// rejected: the target of disable is a block or a task (IEEE 1800-2017 9.6.2)
module top;
  typedef logic value;
  initial disable top.value;
endmodule
