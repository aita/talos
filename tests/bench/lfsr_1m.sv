module lfsr(input logic clk, rst, output logic [31:0] q);
  always_ff @(posedge clk) if (rst) q <= 32'h1; else q <= {q[30:0], q[31] ^ q[21] ^ q[1] ^ q[0]};
endmodule
module t;
  logic clk = 0, rst = 1; logic [31:0] q; logic [31:0] acc = 0; logic [15:0] cnt = 0;
  lfsr u(.*);
  always #1 clk = ~clk;
  always_ff @(posedge clk) if (rst) acc <= 0; else begin cnt <= cnt + 1; acc <= acc + (q & 32'hFF) ^ {16'h0, cnt}; end
  initial begin #4 rst = 0; #2000000 $display("q=%h acc=%h cnt=%0d", q, acc, cnt); $finish; end
endmodule
