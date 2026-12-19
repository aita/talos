// A process sensitive to edges of three signals belongs to three clock
// domains in the JIT (one lazy unit each).
module top;
  reg [3:0] count;
  reg clk = 0, rst_n = 0, set_n = 1;
  always @(posedge clk or negedge rst_n or negedge set_n)
    if (!rst_n) count = 0;
    else if (!set_n) count = 4'b1101;
    else count = count + 1;
  initial begin
    #1 clk = 1; #1 clk = 0;
    $display("%b", count);
    rst_n = 1;
    #1 clk = 1; #1 clk = 0; #1 clk = 1; #1 clk = 0;
    $display("%b", count);
    set_n = 0; #1 $display("%b", count);
    set_n = 1; #1 clk = 1; #1 clk = 0;
    $display("%b", count);
    rst_n = 0; #1 $display("%b", count);
  end
endmodule
