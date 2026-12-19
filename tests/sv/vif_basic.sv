// virtual interfaces: handles to interface instances held in class
// properties, variables and containers; reading and writing their signals,
// waiting on their events and calling their tasks through the handle
interface bus_if(input bit clk);
  logic [7:0] data;
  logic       valid;
  int         id;
  task automatic pulse(int n);
    repeat (n) @(posedge clk);
    valid <= 1;
    @(posedge clk);
    valid <= 0;
  endtask
endinterface

class Driver;
  virtual bus_if vif;
  string name;
  function new(string name, virtual bus_if vif);
    this.name = name;
    this.vif = vif;
  endfunction
  task drive(byte v);
    @(posedge vif.clk);
    vif.data <= v;
    vif.valid <= 1;
    @(posedge vif.clk);
    vif.valid <= 0;
    #1 $display("%0t %s drove %h on bus %0d", $time, name, v, vif.id);
  endtask
endclass

typedef virtual bus_if bus_vif_t;

module top;
  bit clk;
  always #5 clk = ~clk;
  bus_if b0(clk);
  bus_if b1(clk);
  bus_vif_t pool[$];
  initial begin
    b0.id = 10;
    b1.id = 11;
  end
  always @(posedge clk) if (b0.valid) $display("%0t b0 sees %h", $time, b0.data);
  always @(posedge clk) if (b1.valid) $display("%0t b1 sees %h", $time, b1.data);
  initial begin
    Driver d0, d1;
    virtual bus_if v;
    d0 = new("d0", b0);
    d1 = new("d1", b1);
    $display("null=%0d same=%0d", v == null, d0.vif == b0);
    fork
      d0.drive(8'hA0);
      d1.drive(8'hB1);
    join
    v = d1.vif;
    pool.push_back(b0);
    pool.push_back(v);
    foreach (pool[i]) $display("pool[%0d].id=%0d", i, pool[i].id);
    pool[1].pulse(2);
    $display("%0t pulse done valid=%0d", $time, v.valid);
    $finish;
  end
endmodule
