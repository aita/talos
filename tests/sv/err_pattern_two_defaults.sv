// rejected: `default` twice in an assignment pattern (IEEE 1800-2017 10.9.1)
module top;
  int a [4];
  initial a = '{default: 1, default: 2};
endmodule
