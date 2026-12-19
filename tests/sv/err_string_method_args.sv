// rejected: a string method with too many arguments (IEEE 1800-2017 6.16)
module top;
  string s = "abc";
  int n;
  initial n = s.len(1);
endmodule
