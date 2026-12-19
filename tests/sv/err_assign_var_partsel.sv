// rejected: a part select of a variable as the target of a procedural
// continuous assignment (IEEE 1800-2017 10.6.1)
module top;
  logic [7:0] v = 8'h00;
  initial assign v[3:0] = 4'hF;
endmodule
