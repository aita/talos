// Local variables through sequence operators (IEEE 1800-2017 16.10): each
// operand of or / and / intersect gets its own copy; after `or` each thread
// keeps its values, after `and` / `intersect` the threads are merged (a
// variable assigned in one operand only comes from that operand);
// throughout, within and first_match; property operators.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): bit k
  logic [0:15] GO = 16'b0100_0010_0000_0000;
  logic [0:15] A  = 16'b0100_0010_0000_0000;
  logic [0:15] B  = 16'b0111_0011_1000_0000;
  logic [0:15] C  = 16'b0001_0000_1000_0000;
  wire go = GO[i], a = A[i], b = B[i], c = C[i];
  int d, e;
  assign d = i * 10;
  int E[16] = '{0, 0, 10, 10, 10, 0, 0, 10, 10, 10, 0, 0, 0, 0, 0, 0};
  assign e = E[i];
  bit never = 0;

  // or: both threads run on with their own x (the property fails when the
  // last thread ends)
  property p_or;
    int x;
    @(posedge clk) go |-> (((a, x = d) ##1 1) or ((b, x = d + 100) ##2 1)) ##0 (1, $display("%0t or x=%0d", $time, x)) ##0 never;
  endproperty
  a_or: assert property (p_or) else $display("%0t a_or done", $time);

  // and: x from the left operand, y (assigned later) from the right one
  property p_and;
    int x, y;
    @(posedge clk) go |-> (((a, x = d) ##2 1) and (b ##1 (1, y = d + 100))) ##0 (1, $display("%0t and x=%0d y=%0d", $time, x, y));
  endproperty
  a_and: assert property (p_and) $display("%0t a_and pass", $time);

  // and with several matches of one operand
  property p_and2;
    int x;
    @(posedge clk) go |-> (((a, x = d) ##[1:2] (1, x += d)) and (b ##2 1)) ##0 (x == 40, $display("%0t and2 x=%0d", $time, x));
  endproperty
  a_and2: assert property (p_and2) $display("%0t a_and2 pass", $time);
    else $display("%0t a_and2 fail", $time);

  // intersect: both operands end at the same tick
  property p_inter;
    int x, y;
    @(posedge clk) go |-> (((a, x = d) ##1 (1, x += 1) ##1 1) intersect (b ##1 (1, y = d) ##1 1)) ##0 (1, $display("%0t inter x=%0d y=%0d", $time, x, y));
  endproperty
  a_inter: assert property (p_inter) $display("%0t a_inter pass", $time);

  // the boolean of throughout reads the value at the start of throughout
  property p_thru;
    int x;
    @(posedge clk) (go, x = d) |=> ((e == x) throughout (b ##2 1));
  endproperty
  a_thru: assert property (p_thru) $display("%0t a_thru pass", $time);
    else $display("%0t a_thru fail", $time);

  property p_within;
    int x;
    @(posedge clk) (go, x = d) |-> (c && d == x + 20) within (b ##3 1);
  endproperty
  a_within: assert property (p_within) $display("%0t a_within pass", $time);
    else $display("%0t a_within fail", $time);

  // first_match keeps the first match of the threads
  property p_first;
    int x;
    @(posedge clk) go |-> first_match((a, x = d) ##[1:3] (b, x += d)) ##0 (1, $display("%0t first x=%0d", $time, x));
  endproperty
  a_first: assert property (p_first) $display("%0t a_first pass", $time);

  // property operators: implication into if/else and always
  property p_if;
    int x;
    @(posedge clk) (go, x = d) |-> if (x < 50) ##1 (d == x + 10) else nexttime always [0:1] (d > x);
  endproperty
  a_if: assert property (p_if) $display("%0t a_if pass", $time);
    else $display("%0t a_if fail", $time);

  initial begin
    $assertvacuousoff;
    #150 $finish;
  end
endmodule
