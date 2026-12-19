// rejected: a negative replication count (11.4.12.1)
module top;
  localparam int N = -1;
  logic [3:0] a = 4'h5;
  logic [7:0] y;
  initial y = {N{a}};
endmodule
