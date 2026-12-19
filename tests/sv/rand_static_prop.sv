// static random properties (18.4, 18.8): randomized with the object, shared
// by all instances, rand_mode() on them shared too
class A;
  static rand int x;
  rand int y;
  static int cnt;
  constraint c { x > 0; x < 12; y == x + 1; }
endclass
class B extends A;
  constraint d { x == 5; }
endclass
module m;
  A a1 = new, a2 = new;
  B b = new;
  initial begin
    $display("mode %0d %0d", a1.x.rand_mode(), a2.x.rand_mode());
    void'(a1.randomize());
    $display("x in range %0d, y ok %0d, shared %0d", a1.x > 0 && a1.x < 12, a1.y == a1.x + 1, a2.x == a1.x);
    a1.x.rand_mode(0);
    $display("mode %0d %0d", a1.x.rand_mode(), a2.x.rand_mode());
    A::x = 7;
    void'(a2.randomize() with { y == 8; });
    $display("x kept %0d y %0d", A::x, a2.y);
    a2.x.rand_mode(1);
    void'(b.randomize());
    $display("b: x %0d y %0d", b.x, b.y);
  end
endmodule
