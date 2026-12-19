// rejected: a string literal assigned to an unpacked array whose elements
// are of a 4-state type (only arrays of bytes take a string, 5.9)
module top;
  logic [7:0] value [0:3] = "AB";
endmodule
