// rejected: a part select reversed with respect to the declaration (IEEE 1364-2005 5.2.1)
module top;
  reg [7:0] x;
  reg [1:0] y;
  initial y = x[0:1];
endmodule
