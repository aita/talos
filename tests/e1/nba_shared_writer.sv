// A variable assigned by a clocked process and by a level-sensitive one
// (the flop-model notifier pattern `always @(notifier) Q <= 1'bx;`): the
// level-sensitive process runs only when woken, so it must not undo later
// clock-edge assignments.
module t;
  reg clk = 0;
  always #5 clk = ~clk;

  // the reported case: the clocked commits after the notifier write stick
  reg n = 0, q = 0; reg [3:0] c = 0;
  always @(posedge clk) begin q <= 1; c <= c + 1; end
  always @(n) q <= 1'b0;

  // both writers in the same time step: the clocked process wakes the
  // level-sensitive one through a non-blocking assignment
  reg [3:0] k = 0; reg m = 0, r = 0;
  always @(posedge clk) begin k <= k + 1; r <= 1; m <= m | (k == 2); end
  always @(m) r <= 1'b0;

  // vectors, blocking writes and a testbench thread as the other writer
  reg [7:0] v = 0, w = 0; reg [3:0] s = 0, u = 0;
  always @(posedge clk) begin v <= v + 8'h11; w <= w + 1; end
  always @(s) v <= {s, 4'h0};
  always @(u) w = {4'h0, u} + 8'h80;
  reg [7:0] y = 0; reg [7:0] a = 0;
  always @(a) y = a;

  initial begin
    #26 n = 1; s = 4'h5; u = 4'h3; y = 8'h77;
    #2 $display("t=%0t q=%b c=%0d v=%h w=%h y=%h", $time, q, c, v, w, y);
    #8 $display("t=%0t q=%b c=%0d v=%h w=%h y=%h", $time, q, c, v, w, y);
    #10 $display("t=%0t q=%b c=%0d v=%h w=%h y=%h", $time, q, c, v, w, y);
    a = 8'h12;
    #1 $display("t=%0t y=%h", $time, y);
    #10 $display("t=%0t y=%h", $time, y);
    $finish(0);
  end
  always @(posedge clk) #1 $display("t=%0t k=%0d m=%b r=%b", $time, k, m, r);
endmodule
