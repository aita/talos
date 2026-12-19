// Property operators: not, and, or, if/else, implies, iff, until family,
// always, s_eventually / eventually [m:n], nexttime, followed-by, strong /
// weak sequences and failures of strong obligations at the end of the
// simulation.
//
// Tick k is the rising edge at time 10k+5; the simulation ends at time 120
// (after tick 11):
//   tick  0 1 2 3 4 5 6 7 8 9 10 11
//   a     1 1 1 0 0 1 1 1 1 0  0  0
//   b     0 0 1 0 1 0 0 0 1 0  0  0
//   c     0 1 0 0 1 0 0 1 0 0  1  0
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  localparam logic [11:0] A = 12'b0001_1110_0111;
  localparam logic [11:0] B = 12'b0001_0001_0100;
  localparam logic [11:0] C = 12'b0100_1001_0010;
  int k = 0;
  always @(negedge clk) k <= k + 1;
  wire a = A[k], b = B[k], c = C[k];
  initial #120 $finish;

  default clocking @(posedge clk); endclocking

  // not: a ##1 b must not happen (a1 b2, a7 b8)
  p_not: assert property (not (a ##1 b));
  // and / or of properties
  p_and: assert property ((a |-> ##[0:1] c) and (b |-> !c));
  p_or: assert property (c or (a ##1 a));
  // if / else
  p_if: assert property (if (b) ##1 !b else ##1 (a || b || c));
  // implies / iff (both operands evaluated from the same tick)
  p_impl: assert property (b implies a);
  p_iff: assert property (b iff c);
  // until: a holds until (and excluding) the tick where c holds
  p_until: assert property ($rose(a) |-> a until c);
  p_until_with: assert property ($rose(a) |-> a until_with c);
  // after a falls, !a holds until b; s_until requires b to happen: the
  // attempt at tick 9 is still pending at the end and fails there, while the
  // weak form passes
  p_s_until: assert property ($fell(a) |-> !a s_until b);
  p_w_until: assert property ($fell(a) |-> !a until b);
  // always with a range: after c, a holds at the next 1..2 ticks
  p_always: assert property (c |-> always [1:2] a);
  // bounded eventually (weak) and s_eventually (strong)
  p_ev: assert property (c |-> eventually [1:3] b);
  p_sev: assert property (b |=> s_eventually c);
  // nexttime: nexttime [2] a after b
  p_next: assert property (b |-> nexttime [2] a);
  p_snext: assert property (c |-> s_nexttime [2] b) $display("%0t p_snext ok", $time);
  // followed-by: a must be followed by c within two ticks
  p_fb: assert property (a ##1 !a #=# ##[0:1] c);
  // strong sequence: fails at the end if it has not completed
  p_strong: assert property (c |-> strong(##[1:$] b));
  p_weak: assert property (c |-> weak(##[1:$] b));
  // cover of an implication: only nonvacuous successes count
  c_always: cover property ((a && !b) |=> always [0:1] a) $display("%0t c_always", $time);
endmodule
