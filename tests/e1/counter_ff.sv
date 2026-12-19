module cnt #(parameter W=4)(input logic clk, rst, output logic [W-1:0] q);
always_ff @(posedge clk) if (rst) q <= 0; else q <= q + 1; endmodule
module t; logic clk=0, rst=1; logic [3:0] q; cnt #(4) u(.clk(clk), .rst(rst), .q(q));
always #5 clk=~clk; initial begin #12 rst=0; #100 $display("q=%0d", q); $finish; end
always @(q) $display("%0t q=%0d", $time, q); endmodule
