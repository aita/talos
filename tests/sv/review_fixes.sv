// regressions: a virtual task call evaluates its object once; insert() keeps
// a queue's bound; $finish in an assertion action runs the postponed region
class Base;
  int id;
  function new(int i); id = i; endfunction
  virtual task run(); $display("base %0d", id); endtask
endclass
class Derived extends Base;
  function new(int i); super.new(i); endfunction
  virtual task run(); #1 $display("derived %0d at %0t", id, $time); endtask
endclass
class Quick extends Base;
  function new(int i); super.new(i); endfunction
  virtual task run(); $display("quick %0d", id); endtask
endclass

module t;
  Base q[$];
  int bq[$:3];
  logic clk = 0, a = 1;
  always #5 clk = ~clk;
  initial begin
    Derived d; Quick k;
    for (int i = 0; i < 4; i++) begin
      if (i % 2) begin k = new(i); q.push_back(k); end
      else begin d = new(i); q.push_back(d); end
    end
    while (q.size() > 0) q.pop_front().run();
    $display("left %0d", q.size());
    bq = '{1, 2, 3, 4};
    bq.insert(0, 9);
    $display("bq %0d %p", bq.size(), bq);
    bq.insert(4, 7);
    $display("bq %0d %p", bq.size(), bq);
    #20 a = 0;
  end
  assert property (@(posedge clk) a) else begin
    $strobe("strobe at %0t", $time);
    $finish;
  end
endmodule
