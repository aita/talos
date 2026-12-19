// rejected: a bind directive whose target path names no instance (23.11)
module chk (input logic q);
endmodule
module top;
  logic q;
  bind u_missing chk i_chk (.q);
endmodule
