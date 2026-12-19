// constraint prototypes (18.5.1, 18.5.2): explicit and implicit external
// constraint blocks defined outside the class (also for a nested class and
// in a package), an implicit prototype without a definition, pure
// constraints overridden in derived classes, constraint_mode on them
package p;
  class P;
    rand bit [7:0] v;
    extern constraint cv;
  endclass
  constraint P::cv { v == 8'h5a; }
endpackage
module t;
  class A;
    rand int b;
    rand int c;
    extern constraint cb;
    constraint cc;
    constraint none;
    class In;
      rand int z;
      extern constraint cz;
    endclass
  endclass
  constraint A::cb { b inside {[10:12]}; }
  constraint A::cc { c == b + 1; };
  constraint A::In::cz { z == -3; }
  virtual class V;
    rand int x;
    pure constraint cx;
  endclass
  class D1 extends V;
    constraint cx { x == 7; }
  endclass
  class D2 extends V;
    extern constraint cx;
  endclass
  constraint D2::cx { x == 9; }
  initial begin
    A a = new;
    A::In in = new;
    D1 d1 = new;
    D2 d2 = new;
    V v;
    p::P pp = new;
    int ok = 1;
    repeat (20) begin
      if (!a.randomize()) ok = 0;
      if (!(a.b inside {[10:12]}) || a.c != a.b + 1) ok = 0;
    end
    $display("A %0d", ok);
    a.cc.constraint_mode(0);
    void'(a.randomize() with { c == 100; });
    $display("cc off: c=%0d b ok=%0d", a.c, a.b inside {[10:12]});
    void'(in.randomize());
    v = d1;
    void'(v.randomize());
    $display("In.z=%0d D1.x=%0d", in.z, d1.x);
    v = d2;
    void'(v.randomize());
    void'(pp.randomize());
    $display("D2.x=%0d P.v=%h", d2.x, pp.v);
  end
endmodule
