// Assertion control ($assertoff, $asserton, $assertkill), named clocking
// blocks, clocking events with iff and on negedge, assertions in generate
// loops, property declarations with their own clock and disable iff, cover
// sequence, and $finish from an action block.
module t;
  logic clk = 0, en = 1, rst = 0;
  logic [7:0] v = 0;
  always #5 clk = ~clk;
  always @(negedge clk) v <= v + 1;

  clocking cb @(posedge clk);
  endclocking
  default clocking cb;

  // v is odd every other tick: fails at every even v unless turned off
  a_odd: assert property (v[0]) else $display("%0t a_odd failed (v=%0d)", $time, $sampled(v));
  // a two-tick obligation: killed attempts never report
  a_two: assert property (v[1:0] == 2'd1 |-> ##2 v[1:0] == 2'd2) else $display("%0t a_two failed", $time);

  // property with its own (falling-edge) clock and disable iff: v is sampled
  // as 6 at the falling edge at 70 (while rst is set) and as 9 at 100
  property p_neg(x);
    @(negedge clk) disable iff (rst) x != 8'd6 && x != 8'd9;
  endproperty
  a_neg: assert property (p_neg(v)) else $display("%0t a_neg failed", $time);

  // clocking event with iff: only ticks while en is set
  a_iff: assert property (@(posedge clk iff en) v != 8'd12) else $display("%0t a_iff failed", $time);

  for (genvar i = 0; i < 3; i++) begin : g
    a_gen: assert property (v != 8'(4 * i + 9)) else $display("%0t g[%0d] failed", $time, i);
  end

  c_seq: cover sequence (v == 8'd14 ##1 v == 8'd15) $display("%0t c_seq", $time);
  a_fin: assert property (v < 8'd17) else begin
    $display("%0t a_fin: finishing", $time);
    $finish;
  end

  initial begin
    #22 $assertoff;            // ticks 25..45: no new attempts
    #30 $asserton;             // from tick 55
    #10 $assertkill(0, a_two); // kills the attempt started at tick 55
    $asserton(0, t.a_two);
    rst = 1;
    #10 rst = 0;
    en = 0;
    #20 en = 1;
  end
endmodule
