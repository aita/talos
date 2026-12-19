// randomize(null) only checks the constraints (18.11.1); static constraint
// blocks share their constraint_mode between instances (18.9)
class C;
  rand int a;
  static constraint cs { a == 1; }
  constraint cn { a < 100; }
  extern static constraint ce;
endclass
constraint C::ce { a > -100; }
class D extends C;
  constraint cs { a == 2; }
endclass
class N;
  rand int a;
  constraint c { a inside {[1:10]}; }
endclass
module m;
  C c1 = new, c2 = new;
  D d = new;
  N n = new;
  initial begin
    void'(c1.randomize());
    $display("%0d %0d %0d", c1.a, c1.cs.constraint_mode(), c2.cs.constraint_mode());
    c1.cs.constraint_mode(0);
    $display("%0d %0d", c1.cs.constraint_mode(), c2.cs.constraint_mode());
    void'(c2.randomize() with { a == 50; });
    $display("%0d", c2.a);
    void'(d.randomize());
    $display("d %0d %0d", d.a, d.cs.constraint_mode());
    c2.cn.constraint_mode(0);
    $display("%0d %0d", c1.cn.constraint_mode(), c2.cn.constraint_mode());
    c1.ce.constraint_mode(0);
    $display("ce %0d", c2.ce.constraint_mode());
    n.a = 5;
    $display("null %0d a=%0d", n.randomize(null), n.a);
    n.a = 50;
    $display("null %0d a=%0d", n.randomize(null), n.a);
  end
endmodule
