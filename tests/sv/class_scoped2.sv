// class-scoped names: C#(T)::f(), C#(T)::type in declarations, type
// parameters in out-of-class methods and derived classes, typedefs of a
// class used as a scope, static members through C::q.method(), named and
// omitted arguments, defaults that call methods, typedefs inside methods
package pk;
  class Reg #(type T = int, int N = 2);
    typedef T item_t;
    static T items[$];
    static function void add(T x); items.push_back(x); endfunction
    static function int count(); return items.size(); endfunction
    extern function T scaled(T x);
  endclass
  function Reg::T Reg::scaled(T x);
    return x * N;
  endfunction
  class Derived #(type T = int) extends Reg #(T, 3);
    function T twice(T x); return scaled(x) + scaled(x); endfunction
  endclass
endpackage

class Opts;
  int base = 100;
  function int def_val(); return base + 1; endfunction
  function int f(int a, int b = 5, int c = def_val());
    return a * 10000 + b * 1000 + c;
  endfunction
  function int g(int x = 1, int y = 2); return x * 10 + y; endfunction
endclass

module top;
  import pk::*;
  typedef Reg #(byte) breg_t;
  Reg #(int)::item_t v = 7;
  initial begin
    Opts o = new;
    Derived #(int) d = new;
    Reg #(int)::add(3);
    Reg #(int)::add(4);
    breg_t::add(8'sd5);
    $display("count int=%0d byte=%0d size=%0d", Reg #(int)::count(), breg_t::count(), Reg #(int)::items.size());
    $display("scaled=%0d twice=%0d v=%0d", d.scaled(v), d.twice(v), v);
    $display("f=%0d", o.f(1));
    $display("f=%0d", o.f(1, .c(2)));
    $display("f=%0d", o.f(.b(9), .a(2)));
    $display("g=%0d", o.g(, 7));
    begin
      typedef bit [3:0] nib_t;
      nib_t n = 4'hF;
      n++;
      $display("nib=%0d %s", n, $typename(n));
    end
    $finish;
  end
endmodule
