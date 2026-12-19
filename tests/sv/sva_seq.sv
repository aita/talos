// Sequence operators: repetition ([*n], [*m:n], [*], [+], [->n], [=n]),
// and, or, intersect, within, throughout, first_match, ##[m:$] and
// sequence .triggered.
//
// Tick k is the rising edge at time 10k+5; bit k of A/B/C is the value of
// a/b/c at tick k:
//   tick  0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15
//   a     1 0 1 1 0 0 1 0 0 0  1  1  1  0  0  0
//   b     0 1 0 1 1 0 0 1 0 1  0  0  1  1  0  0
//   c     0 0 1 0 0 1 0 0 1 0  0  1  0  0  1  0
module t;
  logic clk = 0;
  always #5 clk = ~clk;
  localparam logic [15:0] A = 16'b0001_1100_0100_1101;
  localparam logic [15:0] B = 16'b0011_0010_1001_1010;
  localparam logic [15:0] C = 16'b0100_1001_0010_0100;
  int k = 0;
  always @(negedge clk) k <= k + 1;
  wire a = A[k], b = B[k], c = C[k];
  initial #160 $finish;

  default clocking @(posedge clk); endclocking

  // consecutive repetition: a twice then b (ticks 2-3 then 4; 10-11 then 12)
  c_rep: cover property (a[*2] ##1 b) $display("%0t c_rep", $time);
  // ranged repetition: a for 1..3 ticks then b; the attempt at 10 matches
  // through a[*2] (ticks 10-11 a, b at 12)
  c_rng: cover property (a[*1:3] ##1 b) $display("%0t c_rng", $time);
  // [+] and [*]: a[+] = a[*1:$]; b[*] ##1 c may skip b entirely
  c_plus: cover property (c ##1 a[+] ##1 b) $display("%0t c_plus", $time);
  c_star: cover property (a ##1 b[*] ##1 c) $display("%0t c_star", $time);
  // goto: the second b after a (b may be absent at the start tick)
  c_goto: cover property (a ##1 b[->2] ##1 c) $display("%0t c_goto", $time);
  // non-consecutive: exactly one c, and the match may extend past it
  c_ncon: cover property (b ##1 c[=1] ##0 a) $display("%0t c_ncon", $time);
  // and: both start together, the match ends with the later one
  c_and: cover property ((a ##1 b) and (a ##2 a)) $display("%0t c_and", $time);
  // or
  c_or: cover property (c ##1 (a or b)) $display("%0t c_or", $time);
  // intersect: same start and end
  c_int: cover property ((a ##[1:3] b) intersect (a[*1:4])) $display("%0t c_int", $time);
  // within: c occurs while a ##[1:4] b is running
  c_win: cover property (c within (a ##[1:4] b)) $display("%0t c_win", $time);
  // throughout: !c holds from b until the second following a
  c_thr: cover property (b ##1 (!c throughout a[->2])) $display("%0t c_thr", $time);
  // first_match: only the earliest of the b's after a
  c_fm: cover property (first_match(a ##[1:5] b) ##1 c) $display("%0t c_fm", $time);
  // unbounded delay: a, then eventually c
  c_inf: cover property (b ##1 b ##[1:$] c) $display("%0t c_inf", $time);

  // .triggered: true at the end tick of any match of s_ab
  sequence s_ab;
    a ##1 b;
  endsequence
  a_trig: assert property (s_ab.triggered |-> b) else $error("triggered without b");
  c_trig: cover property (s_ab.triggered ##1 a) $display("%0t c_trig", $time);
endmodule
