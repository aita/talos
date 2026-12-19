// Subroutine calls attached to sequences (IEEE 1800-2017 16.11): run at
// each match of each attempt, in the order of the match items, with the
// local variable values at that point and the sampled values of design
// variables; they run in the Reactive region (after the Observed region in
// which the match was found), and do not change the assertion's result.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): bit k
  logic [0:11] GO = 12'b0110_0000_0000;
  logic [0:11] B  = 12'b0001_0000_0000;
  wire go = GO[i], b = B[i];
  int d;
  assign d = i * 10;
  int log_sum = 0;
  int q = 0;
  always @(posedge clk) q <= q + 1;

  task automatic note(string tag, int v);
    $display("%0t note %s v=%0d", $time, tag, v);
    log_sum += v;
  endtask

  function void fnote(int v);
    $display("%0t fnote v=%0d", $time, v);
  endfunction

  // the argument is the sampled value of q; the body reads its current value
  task qnote(int v);
    $display("%0t qnote arg=%0d now=%0d", $time, v, q);
  endtask

  // calls see the value of x at their place in the list; d is sampled
  sequence s_items;
    int x;
    (go, x = d, note("first", x), x++, note("second", x), fnote(x * 2), qnote(q)) ##1 (1, $display("%0t last x=%0d d=%0d", $time, x, d));
  endsequence
  c_items: cover sequence (@(posedge clk) s_items);

  // two attempts (started at ticks 1 and 2) match at tick 3: the call runs
  // once for each
  a_twice: assert property (@(posedge clk) go |-> ##[1:2] (b, $display("%0t twice", $time)));

  // the value seen by later reads of a variable set by a task called from a
  // match item is the one after the Reactive region
  always @(posedge clk) if (i == 4) $display("%0t log_sum=%0d", $time, log_sum);

  initial #100 $finish;
endmodule
