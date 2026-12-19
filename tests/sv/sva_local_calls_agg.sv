// subroutine calls in sequence match items (IEEE 1800-2017 16.11) with whole
// unpacked arrays, containers and class handles as arguments: the values are
// copied at the match, in the order of the match items; the call runs in
// the Reactive region
class C;
  int v;
  function new(int v); this.v = v; endfunction
endclass
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int data = 0;
  always @(negedge clk) data <= data + 1;
  int marr[3] = '{7, 8, 9};
  C objs[2];
  initial begin
    objs[0] = new(10);
    objs[1] = new(11);
  end
  function void show(string tag, int a[2], int q[$], C h);
    $display("%0t %s a=%p q=%p h=%0d", $time, tag, a, q, h.v);
  endfunction
  property p;
    int a[2];
    int q[$] = {};
    C h;
    @(posedge clk) (1, a[0] = data, a[1] = 2 * data, q.push_back(data), h = objs[data % 2],
                    $display("%0t a=%p q=%p marr=%p", $time, a, q, marr), q.push_back(100),
                    show("m1", a, q, h), h = objs[(data + 1) % 2])
      ##1 (1, q.push_back(data), show("m2", a, q, h));
  endproperty
  a_p: assert property (p);
  initial begin
    #12 marr[1] = 0;
    #20 $finish;
  end
endmodule
