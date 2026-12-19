// a variable array driven by a continuous assignment cannot also be
// written procedurally
module top;
  logic [7:0] p[1:0];
  logic [7:0] q[1:0];
  assign q = p;
  initial q[0] = 8'd0;
endmodule
