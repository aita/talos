// rejected: a bit select of a variable as the target of a force
// (IEEE 1800-2017 10.6.2: only nets may be forced in part)
module top;
  logic [7:0] v = 8'h00;
  initial force v[3] = 1'b1;
endmodule
