// Timing controls in the action blocks of concurrent assertions (IEEE
// 1800-2017 16.14.1: an action block is a statement). Each run of an action
// block with timing controls is a process of its own, so that runs of
// successive failures overlap; the action block of an expect statement is
// run by the waiting process.
module t;
  logic clk = 0;
  always #5 clk = ~clk;      // rising edges at 5, 15, 25, ...
  logic a = 0, b = 1, c = 0;
  int n = 0;
  event e;
  initial begin #12 a = 1; #10 a = 0; end    // a = 1 at the tick 15
  initial begin #12 b = 0; #16 b = 1; end    // b = 0 at the ticks 15, 25
  initial begin #32 c = 1; #6 c = 0; end     // c = 1 at the tick 35

  // fails at 25; the action block waits for #3, then for the event at 40
  a1: assert property (@(posedge clk) a |=> a)
    else begin
      $display("%0t a1 fail", $time);
      #3 $display("%0t a1 after #3", $time);
      @(e) $display("%0t a1 after e", $time);
    end

  // fails at 15 and 25: the two runs overlap
  a2: assert property (@(posedge clk) b)
    else begin
      automatic int k;
      k = ++n;
      #12 $display("%0t a2 run %0d done", $time, k);
    end

  // a pass statement with a delay
  c3: cover property (@(posedge clk) a) #1 $display("%0t c3 hit", $time);

  initial begin
    #40 -> e;
  end

  initial begin
    #30;
    expect (@(posedge clk) c) begin #1 $display("%0t expect pass", $time); end
    else $display("%0t expect fail", $time);
    $display("%0t after expect", $time);
    expect (@(posedge clk) c) $display("%0t expect pass", $time);
    else begin #2 $display("%0t expect fail", $time); end
    $display("%0t after expect", $time);
    #20 $finish;
  end
endmodule
