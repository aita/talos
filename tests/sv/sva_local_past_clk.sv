// $past of a local variable with a clocking event of its own (IEEE 1800-2017
// 16.9.3, 16.10): the history of each pending thread moves at the ticks of
// that clock, taking the thread's value of the expression after the
// assertions of the time step were evaluated; before a thread's first such
// tick the history holds the value at time 0 with the local variables at
// their initial values.
module top;
  logic clk = 0, c2 = 0;
  always #5 clk = ~clk;
  initial begin
    #15 c2 = 1;
    #1 c2 = 0;
    #19 c2 = 1;
    #1 c2 = 0;
  end
  int data = 0;
  always @(negedge clk) data <= data + 1;
  property p;
    int x;
    @(posedge clk) (1, x = data) ##1 (1, x = x + 10) ##1
      (1, $display("%0t start %0d: x=%0d past_c2=%0d past2_c2=%0d past=%0d", $time, x - 10, x,
                   $past(x, 1, , @(posedge c2)), $past(x, 2, , @(posedge c2)), $past(x)));
  endproperty
  a: assert property (p);
  initial #50 $finish;
endmodule
