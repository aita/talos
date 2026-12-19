// Sequence and property declarations: sequence/property-typed formals,
// typed formals with defaults, nested instances, a clock taken from a
// sequence declaration, and empty matches (IEEE 1800-2017 §16.9.2.1).
//
// Same stimulus as sva_seq.sv:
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
  wire [1:0] ab = {a, b};
  initial #160 $finish;

  // the clock comes from the declaration
  sequence s_a_clk;
    @(posedge clk) a;
  endsequence
  sequence s_then(sequence x, y, int unsigned d = 1);
    x ##d y;
  endsequence
  property p_imp(sequence ante, property cons);
    ante |-> cons;
  endproperty
  // a typed formal: the actual is converted to the formal's type
  sequence s_bit(bit [0:0] v);
    v;
  endsequence

  c_clk: cover property (s_a_clk ##1 b) $display("%0t c_clk", $time);
  c_nest: cover property (@(posedge clk) s_then(s_then(a, b), c, 2)) $display("%0t c_nest", $time);
  // {a, b} converted to one bit keeps b: matches when a and b are both set
  c_bit: cover property (@(posedge clk) a ##0 s_bit(ab)) $display("%0t c_bit", $time);
  a_imp: assert property (@(posedge clk) p_imp(s_then(c, a), ##1 b)) else $display("%0t a_imp failed", $time);

  // empty matches: b[*0:1] may vanish, so this is a ##1 b ##1 c or a ##1 c
  c_e1: cover property (@(posedge clk) a ##1 b[*0:1] ##1 c) $display("%0t c_e1", $time);
  // a leading empty repetition: (empty ##1 b) is b at the start tick
  c_e2: cover property (@(posedge clk) c[*0:1] ##1 b) $display("%0t c_e2", $time);
  // ##0 joins two sequences on the same tick
  c_fuse: cover property (@(posedge clk) (a ##1 b) ##0 (b ##1 a)) $display("%0t c_fuse", $time);
  // repetition of a multi-tick sequence
  c_rep2: cover property (@(posedge clk) (a ##1 b)[*2]) $display("%0t c_rep2", $time);
endmodule
