// sampled value functions of local variables that are whole unpacked arrays,
// containers or class handles (IEEE 1800-2017 16.9.3, 16.10): the history
// holds copies, $stable / $changed compare by value (===)
class C;
  int v;
  function new(int v); this.v = v; endfunction
endclass
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int data = 0;
  always @(negedge clk) data <= data + 1;
  C objs[4];
  initial for (int i = 0; i < 4; i++) objs[i] = new(i);
  property p_arr;
    int a[2];
    @(posedge clk) (1, a[0] = data, a[1] = 0) ##1
      (1, a[1] = data % 2, $display("%0t arr a=%p past=%p stable=%0d changed=%0d", $time, a, $past(a), $stable(a), $changed(a)));
  endproperty
  a_arr: assert property (p_arr);
  property p_q;
    int q[$] = {};
    @(posedge clk) (1, q.push_back(data)) ##1
      (1, q[0] = q[0] * (data % 2), $display("%0t q=%p past=%p stable=%0d", $time, q, $past(q), $stable(q)));
  endproperty
  a_q: assert property (p_q);
  property p_h;
    C h;
    @(posedge clk) (1, h = objs[data % 4]) ##1
      (1, h = objs[(data / 2) % 4], $display("%0t h=%0d stable=%0d changed=%0d", $time, h.v, $stable(h), $changed(h)));
  endproperty
  a_h: assert property (p_h);
  initial #50 $finish;
endmodule
