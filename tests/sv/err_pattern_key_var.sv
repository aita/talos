// rejected: an index key of an array assignment pattern is a constant
// expression (IEEE 1800-2017 10.9.1)
module top;
  int a[4];
  int i;
  initial a = '{i: 1, default: 0};
endmodule
