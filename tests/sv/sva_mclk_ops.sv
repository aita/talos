// Multiply-clocked properties (IEEE 1800-2017 16.13): procedural
// assertions, clocking block events, and tick-counting operators of one
// clock with operands of another.
//
// clk1 rises at 5, 15, 25, ...; clk2 at 7, 21, 35, 49, 63, 77, 91, 105.
// a = 1 at the clk1 ticks 15 and 35; b = 1 at the clk2 ticks 21 and 35;
// c = 1 from time 40 on.
module t;
  logic clk1 = 0, clk2 = 0;
  always #5 clk1 = ~clk1;
  always #7 clk2 = ~clk2;
  logic a = 0, b = 0, c = 0;
  initial begin #12 a = 1; #6 a = 0; #14 a = 1; #6 a = 0; end
  initial begin #18 b = 1; #6 b = 0; #10 b = 1; #2 b = 0; end
  initial #40 c = 1;
  initial begin $assertvacuousoff; #120 $finish; end

  clocking cb @(posedge clk2); endclocking

  // procedural: the always block's clock clocks the antecedent
  // (15 -> 21 pass, 35 -> 49 fail)
  always @(posedge clk1)
    if (a) p1: assert property (1 |=> @(posedge clk2) b) $display("%0t p1 pass", $time);
      else $display("%0t p1 fail", $time);

  // the event of a clocking block is its clocking event (15 -> 21 pass,
  // 35 -> 49 fail)
  q1: assert property (@(posedge clk1) a |=> @(cb) b) $display("%0t q1 pass", $time);
    else $display("%0t q1 fail", $time);
  // ##0 with the clocking block event: coincident at 35
  c1: cover property (@(posedge clk1) a ##0 @(cb) b) $display("%0t c1", $time);

  // nexttime of clk1: the next clk1 tick, then the first clk2 tick at or
  // after it (15 -> 25 -> 35 pass; 35 -> 45 -> 49 fail)
  q2: assert property (@(posedge clk1) a |-> nexttime @(posedge clk2) b) $display("%0t q2 pass", $time);
    else $display("%0t q2 fail", $time);
  // until of clk1: !c at the clk2 ticks that follow its clk1 ticks until c
  // at a clk1 tick (45 for both attempts)
  q3: assert property (@(posedge clk1) a |=> (@(posedge clk2) !c) until (@(posedge clk1) c)) $display("%0t q3 pass", $time);
    else $display("%0t q3 fail", $time);
  // always [0:1] of clk1 (15: clk1 25 and 35 -> b at 35 twice: pass at 35;
  // 35: clk1 45 -> b at 49: fail)
  q4: assert property (@(posedge clk1) a |=> always [0:1] @(posedge clk2) b) $display("%0t q4 pass", $time);
    else $display("%0t q4 fail", $time);
  // s_eventually of clk1 (15 -> 35 pass; 35: b never again, the strong
  // obligation fails at the end)
  q5: assert property (@(posedge clk1) a |=> s_eventually @(posedge clk2) b) $display("%0t q5 pass", $time);
endmodule
