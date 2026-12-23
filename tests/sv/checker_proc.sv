// checker instances in procedural code
checker chk(untyped a, b, event c = $inferred_clock);
  p1: assert property (@c a |=> b) else $display("%0t %m failed", $time);
  if (1) begin : g
    c1: cover property (@c a) $display("%0t %m hit", $time);
  end
  s1: assert final (!(a && b)) else $display("%0t %m a&&b", $time);
endchecker
checker outer(untyped x);
  chk in(x, !x, $inferred_clock);
endchecker
module m(input bit clk, en, input logic x, y);
  always @(posedge clk) begin
    if (en) begin
      chk k(x, y);
    end
  end
  always_ff @(negedge clk) if (en) begin outer o(y); end
endmodule
module top;
  bit clk, en; logic x = 0, y = 0;
  always #5 clk = ~clk;
  m u(.*);
  initial begin
    @(negedge clk) x = 1;
    @(negedge clk) en = 1;
    @(negedge clk) x = 0; y = 1;
    @(negedge clk) x = 1; y = 0;
    @(negedge clk) en = 0;
    @(negedge clk) y = 1;
    @(negedge clk);
    #1 $finish;
  end
endmodule
