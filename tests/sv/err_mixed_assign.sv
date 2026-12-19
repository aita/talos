// rejected: a variable assigned both continuously and procedurally (IEEE 1800-2017 6.5)
module top;
  logic [7:0] v;
  assign v[5:2] = 4'd0;
  initial v[3:2] = 2'd1;
endmodule
