// a parameterized interface class from a package: pkg::I #(T) in implements,
// default arguments of interface methods
package p;
  interface class Getter #(type T = int);
    pure virtual function T get(int k = 3);
    pure virtual function void set(T v);
  endclass
endpackage
import p::*;
class IB implements p::Getter#(int);
  int x;
  virtual function int get(int k = 3); return x * k; endfunction
  virtual function void set(int v); x = v; endfunction
endclass
module t;
  initial begin
    IB ib = new;
    Getter#(int) g = ib;
    p::Getter#(int) g2;
    g.set(5);
    $display("%0d %0d", g.get(), g.get(2));
    g2 = g;
    if ($cast(ib, g2)) $display("back %0d", ib.x);
  end
endmodule
