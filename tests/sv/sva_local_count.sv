// Local variables updated in repetitions (IEEE 1800-2017 16.10): counters
// and accumulators carried through [*0:$], [*m:n] and [*n]; each thread of
// a repetition has its own count.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): bit k
  logic [0:19] A = 20'b0100_0001_0001_0000_0000;
  logic [0:19] B = 20'b0011_1000_1100_1111_0000;
  logic [0:19] D = 20'b0000_0100_0010_0001_0000;
  wire a = A[i], b = B[i], d = D[i];
  int data;
  assign data = i * 10;

  property p_star;
    int c;
    @(posedge clk) (a, c = 0) |=> ((b, c++)[*0:$] ##1 (d && c == 3));
  endproperty
  a_star: assert property (p_star) $display("%0t a_star pass", $time);
    else $display("%0t a_star fail", $time);

  property p_range;
    int c;
    @(posedge clk) (a, c = 0) ##1 (b, c += 2)[*2:3] ##1 (d && c == 6) |-> 1;
  endproperty
  c_range: cover property (p_range) $display("%0t c_range hit", $time);

  // the sum of `data` over the three ticks after a
  sequence s_sum;
    int sum;
    (a, sum = 0) ##1 (1, sum += data)[*3] ##0 (1, $display("%0t s_sum sum=%0d", $time, sum));
  endsequence
  c_sum: cover sequence (@(posedge clk) s_sum);

  // a count of non-consecutive events (goto repetition of b, counted by
  // a match item on the repeated sequence)
  property p_goto;
    int n;
    @(posedge clk) (a, n = 0) |-> ##1 (b[->1], n++)[*2] ##1 (n == 2, $display("%0t p_goto n=%0d", $time, n));
  endproperty
  a_goto: assert property (p_goto) $display("%0t a_goto pass", $time);
    else $display("%0t a_goto fail", $time);

  initial begin
    $assertvacuousoff;
    #200 $finish;
  end
endmodule
