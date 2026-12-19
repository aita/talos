module ram(input clk, we, input [3:0] addr, input [7:0] wd, output logic [7:0] rd);
logic [7:0] m [16]; always_ff @(posedge clk) begin if (we) m[addr] <= wd; rd <= m[addr]; end endmodule
module t; logic clk=0, we; logic [3:0] addr; logic [7:0] wd, rd; ram r(.*); always #1 clk=~clk;
initial begin we=1; for (int i=0;i<4;i++) begin addr=i; wd=i*11; @(posedge clk); #0; end we=0;
 for (int i=0;i<5;i++) begin addr=i; @(posedge clk); @(negedge clk); $display("%0d %0d", addr, rd); end $finish; end endmodule
