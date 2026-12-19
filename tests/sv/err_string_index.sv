// rejected: a string used as the index of a fixed-size array (7.4.6)
module top;
  logic [7:0] m [0:3];
  string s = "a";
  initial m[s] = 1;
endmodule
