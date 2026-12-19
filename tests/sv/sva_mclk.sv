// Multiply-clocked sequences and properties (IEEE 1800-2017 16.13).
//
// Two unrelated clocks: clk1 rises at 5, 15, 25, ... and clk2 at 7, 21,
// 35, 49, 63, 77, 91, 105, 119, 133, 147; they coincide at 35 and 105.
// Signals change at even times, so each tick samples a stable value:
//   a = 1 at the clk1 ticks 15, 35, 85      d = 1 at clk1 25, 45
//   e = 1 at clk1 15, 85                    g = 1 at clk1 135
//   b = 1 at the clk2 ticks 21, 35, 91      c = 1 at clk2 49, 63, 91, 105
//   f = 1 at clk2 35                        h = 0
module t;
  logic clk1 = 0, clk2 = 0;
  always #5 clk1 = ~clk1;
  always #7 clk2 = ~clk2;
  logic a = 0, b = 0, c = 0, d = 0, e = 0, f = 0, g = 0, h = 0;
  initial begin #12 a = 1; #6 a = 0; #14 a = 1; #6 a = 0; #44 a = 1; #6 a = 0; end
  initial begin #18 b = 1; #6 b = 0; #10 b = 1; #2 b = 0; #52 b = 1; #6 b = 0; end
  initial begin #44 c = 1; #26 c = 0; #18 c = 1; #22 c = 0; end
  initial begin #22 d = 1; #6 d = 0; #14 d = 1; #6 d = 0; end
  initial begin #12 e = 1; #6 e = 0; #64 e = 1; #6 e = 0; end
  initial begin #30 f = 1; #10 f = 0; end
  initial begin #132 g = 1; #6 g = 0; end
  initial begin
    $assertvacuousoff;
    #150 $finish;
  end

  default clocking @(posedge clk1); endclocking

  clocking cb2 @(posedge clk2);
    sequence sb;
      b;
    endsequence
  endclocking

  // ##1: b at the first clk2 tick strictly after the clk1 tick of a
  // (15 -> 21, 85 -> 91; 35 -> 49 where b is 0)
  cA: cover property (@(posedge clk1) a ##1 @(posedge clk2) b) $display("%0t cA", $time);
  // ##0: b at the first clk2 tick at or after it (35 -> 35, coincident)
  cB: cover property (@(posedge clk1) a ##0 @(posedge clk2) b) $display("%0t cB", $time);
  // the clock changes twice: d at the first clk1 tick after the clk2 tick
  cO: cover property (@(posedge clk1) a ##1 @(posedge clk2) b ##1 @(posedge clk1) d) $display("%0t cO", $time);

  // implication across clocks; the default error message reports the
  // failure of the attempt started at 35 at the clk2 tick 49
  aC: assert property (@(posedge clk1) a |=> @(posedge clk2) b);
  // overlapping: 35 -> 35
  aD: assert property (@(posedge clk1) a |-> @(posedge clk2) b) $display("%0t aD pass", $time);
    else $display("%0t aD fail", $time);

  // .matched (16.13.5): a match of s2 (clk2) is seen at the first clk1
  // tick at or after it (63 -> 65, 105 -> 105); .triggered only in the
  // same time step (105)
  sequence s2;
    @(posedge clk2) c ##1 c;
  endsequence
  cE: cover property (@(posedge clk1) s2.matched) $display("%0t cE", $time);
  cF: cover property (@(posedge clk1) s2.triggered) $display("%0t cF", $time);

  // and / or / not / if of differently clocked properties (16.13.2): each
  // operand starts at the first tick of its own clock
  aG: assert property (@(posedge clk1) a |=> (d and @(posedge clk2) b)) $display("%0t aG pass", $time);
    else $display("%0t aG fail", $time);
  aH: assert property (@(posedge clk1) a |=> (d or @(posedge clk2) b)) $display("%0t aH pass", $time);
    else $display("%0t aH fail", $time);
  aI: assert property (@(posedge clk1) a |=> not @(posedge clk2) b) $display("%0t aI pass", $time);
    else $display("%0t aI fail", $time);
  aJ: assert property (@(posedge clk1) a |-> if (e) @(posedge clk2) b else @(posedge clk2) !b) $display("%0t aJ pass", $time);
    else $display("%0t aJ fail", $time);

  // clock flow (16.13.3): clk2 flows out of the parentheses into the
  // consequent: f at the clk2 tick after the antecedent's match
  // (21 -> 35 pass, 91 -> 105 fail)
  aK: assert property (@(posedge clk1) (a ##1 @(posedge clk2) b) |=> f) $display("%0t aK pass", $time);
    else $display("%0t aK fail", $time);

  // the default clocking clocks the antecedent
  aL: assert property (a |=> @(posedge clk2) b) else $display("%0t aL fail", $time);
  // a sequence declared in a clocking block has its clock
  aM: assert property (@(posedge clk1) a |=> cb2.sb) else $display("%0t aM fail", $time);

  // strong and weak obligations pending at the end of the simulation
  aN: assert property (@(posedge clk1) g |=> strong(@(posedge clk2) ##[0:$] h));
  aW: assert property (@(posedge clk1) g |=> weak(@(posedge clk2) ##[0:$] h));
endmodule
