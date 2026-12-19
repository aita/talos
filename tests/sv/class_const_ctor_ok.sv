// valid: an instance constant without an initializer is assigned in the
// constructor (IEEE 1800-2017 8.19)
module top;
  class C;
    const int k;
    static const int s = 3;
    function new(int v);
      k = v * s;
    endfunction
  endclass
  initial begin
    C c = new(4);
    $display("%0d %0d", c.k, C::s);
  end
endmodule
