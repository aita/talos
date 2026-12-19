// program blocks: $exit and several programs (IEEE 1800-2017 §24.7);
// expected output derived by hand.
// - p1 calls $exit at t=12: its other initial procedure (and the thread it
//   forked) are terminated, so "p1 late" is never printed
// - simulation continues while p2 runs; when p2's only initial ends at t=30
//   all programs have ended and $finish is implied, even though the clock
//   in the module would run forever
// - a program that is never instantiated is a top-level instance
module m;
  bit clk;
  always #5 clk = !clk;
endmodule

program p1;
  initial begin
    fork #2 $display("%0t p1 forked", $time); join_none
    #12 $display("%0t p1 exits", $time);
    $exit;
    $display("not reached");
  end
  initial #20 $display("%0t p1 late", $time);
endprogram

program p2;
  initial begin
    repeat (3) @(posedge m.clk) $display("%0t p2 clk", $time);
    #5 $display("%0t p2 done", $time);
  end
endprogram
