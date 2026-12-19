// assertion control tasks with a levels argument and no list (IEEE 1800-2017
// 20.12): they apply to the module instance of the call and the given
// number of levels (0: all) below it; with no argument at all, to every
// assertion
module sub(input logic clk, input logic v);
  s_a: assert property (@(posedge clk) v) else $display("%0t m.u.s_a fail", $time);
endmodule

module mid(input logic clk, input logic v);
  m_a: assert property (@(posedge clk) v) else $display("%0t m.m_a fail", $time);
  sub u(clk, v);
  initial begin
    #10 $assertoff(1);   // m_a only
    #30 $asserton(0);    // m_a and u.s_a
  end
endmodule

module top;
  logic clk = 0, x = 0;
  always #5 clk = ~clk;
  t_a: assert property (@(posedge clk) x) else $display("%0t t_a fail", $time);
  mid m(clk, x);
  initial begin
    #20 $assertoff(2);   // t_a and m.m_a, not m.u.s_a
    #30 $assertoff;      // everything
    #10 $finish;
  end
endmodule
