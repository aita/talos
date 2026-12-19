// A class handle initialized at its declaration with a constructor taking
// an interface instance of the module (`drv d = new(dut_if);`), and
// procedural writes through virtual interfaces in class methods to an
// interface instance whose other signals are continuously assigned: a
// write through a virtual interface is not a procedural driver of every
// instance it could reach (6.5).
interface sif #(parameter type T = logic) (input logic clk);
  T data;
  logic valid, ready;
endinterface
package pk;
  class drv #(parameter type T = logic, parameter int D = 2);
    virtual sif #(.T(T)) s;
    function new(virtual sif #(.T(T)) s); this.s = s; endfunction
    function void reset_in(); s.valid = 1'b0; endfunction
    function void reset_out(); s.ready = 1'b0; endfunction
    task send(T x); s.data = x; s.valid = 1; #D; endtask
  endclass
endpackage
module t;
  logic clk = 0;
  typedef logic [7:0] p_t;
  sif #(.T(p_t)) in_if (.clk);
  sif #(.T(p_t)) out_if (.clk);
  assign in_if.ready = 1'b1;
  typedef pk::drv #(.T(p_t), .D(3)) d_t;
  d_t din = new(in_if);
  d_t dout = new(out_if);
  initial begin
    din.reset_in();
    dout.reset_out();
    din.send(8'h5a);
    $display("%0t %h %b %b %b", $time, in_if.data, in_if.valid, in_if.ready, out_if.ready);
  end
endmodule
