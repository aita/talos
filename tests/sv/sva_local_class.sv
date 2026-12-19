// Local variables (IEEE 1800-2017 16.10) of class handle, event and struct
// (holding a class handle) types, and a queue of class handles. A pending
// assertion thread keeps the objects its local variables refer to alive:
// here the threads hold the only references while the garbage collector
// runs (the allocation loop forces collections).
class C;
  int v;
  function new(int v);
    this.v = v;
  endfunction
endclass

module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): i == k
  C g, junk;
  event ea, eb;
  typedef struct { C c; int n; } sc_t;

  property p_c;
    C h;
    @(posedge clk) (i == 1, h = g) |-> ##5 (h != null && h.v == 7, $display("%0t h.v=%0d", $time, h.v));
  endproperty
  a_c: assert property (p_c) else $display("%0t a_c fail", $time);

  property p_s;
    sc_t s;
    @(posedge clk) (i == 1, s.c = g, s.n = 3) |-> ##5 (s.c != null && s.n == 3, $display("%0t s.n=%0d", $time, s.n));
  endproperty
  a_s: assert property (p_s) else $display("%0t a_s fail", $time);

  property p_cq;
    C hq[$];
    @(posedge clk) (i == 1, hq = {g, g}) |-> ##5 (hq[1].v == 7, $display("%0t hq[1].v=%0d", $time, hq[1].v));
  endproperty
  a_cq: assert property (p_cq) else $display("%0t a_cq fail", $time);

  property p_e;
    event e;
    @(posedge clk) (i inside {1, 2}, e = (i == 1) ? ea : eb) ##1 (1, $display("%0t e==ea %0d e==eb %0d", $time, e == ea, e == eb));
  endproperty
  c_e: cover property (p_e);

  initial begin
    $assertvacuousoff;
    g = new(7);
    #20;
    g = null;
    #22;
    repeat (50000) junk = new(0);
    junk = null;
    #40 $finish;
  end
endmodule
