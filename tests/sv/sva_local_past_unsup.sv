// not supported: a sampled value function of a local variable with a
// clocking event of its own (the history of a local variable moves with the
// clock ticks of its thread), or of a whole unpacked array, container or
// class handle. These assertions are ignored with a note; the others run.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int data = 0;
  property p_clk;
    int x;
    @(posedge clk) (1, x = data) ##1 ($past(x, 1, 1'b1, @(negedge clk)) == 0);
  endproperty
  a_clk: assert property (p_clk) $display("%0t a_clk pass", $time);
  property p_arr;
    int x[2];
    @(posedge clk) (1, x[0] = data, x[1] = data) ##1 $stable(x);
  endproperty
  a_arr: assert property (p_arr) $display("%0t a_arr pass", $time);
  property p_q;
    int q[$] = {};
    @(posedge clk) (1, q.push_back(data)) ##1 $stable(q);
  endproperty
  a_q: assert property (p_q) $display("%0t a_q pass", $time);
  a_ok: assert property (@(posedge clk) data == 0) $display("%0t a_ok pass", $time);
  initial #20 $finish;
endmodule
