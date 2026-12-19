// abort operators (IEEE 1800-2017 16.12.14) and case properties (16.12.16)
module top;
  logic clk = 0;
  always #10 clk = ~clk;   // posedges at 10, 30, 50, ...
  logic a = 0, b = 0, ab = 0;
  int sel = 0;
  // asynchronous: the abort condition is checked at every time step
  a_acc: assert property (@(posedge clk) a |-> accept_on(ab) ##3 b)
    $display("%0t a_acc pass", $time); else $display("%0t a_acc fail", $time);
  a_rej: assert property (@(posedge clk) a |-> reject_on(ab) ##3 1)
    $display("%0t a_rej pass", $time); else $display("%0t a_rej fail", $time);
  // synchronous: only at clock ticks
  a_sacc: assert property (@(posedge clk) a |-> sync_accept_on(ab) ##3 b)
    $display("%0t a_sacc pass", $time); else $display("%0t a_sacc fail", $time);
  a_srej: assert property (@(posedge clk) a |-> sync_reject_on(ab) ##3 1)
    $display("%0t a_srej pass", $time); else $display("%0t a_srej fail", $time);
  a_case: assert property (@(posedge clk) case (sel)
      0: 1;
      1, 2: a;
      default: b;
    endcase) else $display("%0t a_case fail sel=%0d", $time, sel);
  initial begin
    $assertvacuousoff;
    // attempt at 30: ab pulses between ticks (sampled true at time 40)
    #25 a = 1;
    #10 a = 0;
    #4 ab = 1;
    #2 ab = 0;
    // attempt at 110: no abort; b at 170
    #64 a = 1;
    #10 a = 0;
    #50 b = 1;
    #10 b = 0;
    // attempt at 190: ab from 225 to 235, sampled true at the tick 230
    #10 a = 1;
    #10 a = 0;
    #30 ab = 1;
    #10 ab = 0;
    #10 sel = 1;
    #20 sel = 2; a = 1;
    #20 a = 0;
    #20 sel = 7;
    #20 b = 1;
    // attempt at 270 (a from 265 to 285): no abort, b at 330
    #20 $finish;
  end
endmodule
