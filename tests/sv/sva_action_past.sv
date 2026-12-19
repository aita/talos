// sampled value functions in assertion action blocks use the assertion's
// clock and see the samples of the tick that concluded the assertion
module t;
  logic clk = 0, a = 0;
  int cnt = 0;
  always #5 clk = ~clk;
  always @(posedge clk) cnt <= cnt + 1;
  always @(posedge clk) $display("%0t proc past=%0d rose=%0d", $time, $past(cnt), $rose(a));
  ap: assert property (@(posedge clk) cnt < 3 || cnt > 4)
    else $display("%0t fail cnt=%0d past=%0d past2=%0d rose=%0d stable=%0d", $time, $sampled(cnt), $past(cnt), $past(cnt, 2), $rose(a), $stable(a));
  initial begin
    @(negedge clk); @(negedge clk); @(negedge clk); a = 1;
    #40 $finish;
  end
endmodule
