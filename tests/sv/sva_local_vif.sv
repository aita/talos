// a local variable of virtual interface type (IEEE 1800-2017 16.10)
interface bus(input logic clk);
  logic [7:0] d;
endinterface
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  bus b0(clk), b1(clk);
  virtual bus vb = b0;
  initial begin b0.d = 1; b1.d = 2; end
  always @(negedge clk) begin b0.d <= b0.d + 1; b1.d <= b1.d + 2; end
  property p;
    virtual bus v;
    @(posedge clk) (1, v = vb) ##1 (v.d != 0, $display("%0t d=%0d", $time, v.d));
  endproperty
  a: assert property (p);
  initial begin #22 vb = b1; #30 $finish; end
endmodule
