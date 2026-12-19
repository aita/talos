// sequence and, and the assertion control tasks $assertoff / $asserton /
// $assertkill / $assertcontrol on single assertions: off stops new
// attempts but not one already running, kill also aborts running attempts
// (IEEE 1800-2017 16.9.5, 20.11)
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic a = 0, b = 0, c = 0, d = 0;
  a1: assert property (@(posedge clk) a |-> (b ##1 c) and (##2 d))
    else $display("%0t a1 fail", $time);
  a2: assert property (@(posedge clk) c |=> d)
    else $display("%0t a2 fail", $time);
  c1: cover property (@(posedge clk) (b ##1 c) and (##2 d))
    $display("%0t c1 matched", $time);
  initial begin
    #10 a = 1; b = 1;          // a1 attempt at 15 passes at 35
    #10 a = 0; b = 0; c = 1;
    #10 c = 0; d = 1;
    #10 d = 0;
    #10 a = 1; b = 1;          // a1 attempt at 55 fails at 75, a2 at 75
    #10 a = 0; b = 0; c = 1;
    #10 c = 0;
    #10 $assertoff(0, a2);     // t=80
    #10 c = 1;                 // no a2 failure at 105
    #10 c = 0;
    #10 $asserton(0, top.a2);  // t=110
    a = 1; b = 1;
    #10 a = 0; b = 0; c = 1;   // t=120: a2 fails at 135
    #10 $assertkill(0, a1);    // t=130: the a1 attempt of 115 is aborted
    c = 0;
    #10 $assertcontrol(3);     // t=140: everything on
    #10 a = 1; b = 1;          // t=150
    #10 a = 0; b = 0; c = 1;   // t=160
    #10 $assertcontrol(4, 15, 7, 0, a1, a2);  // t=170: off; running attempts go on
    c = 0;
    #10 a = 1; b = 1;          // t=180: no new attempts
    #10 a = 0; b = 0; c = 1;
    #10 c = 0;
    #20 $finish;
  end
endmodule
