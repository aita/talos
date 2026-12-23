// Override specifiers (IEEE 1800-2023 8.20): `:initial`, `:extends`, `:final`
// on methods, constraints and classes; default constructor arguments (8.17)
module t;
  interface class I;
    pure virtual function int id();
  endclass
  virtual class A implements I;
    rand int x;
    virtual function :initial int f(); return 1; endfunction
    virtual function :extends int id(); return 10; endfunction
    pure virtual function :initial int p(int k);
    virtual task :initial tk(); $display("A.tk"); endtask
    function int plain(); return 5; endfunction
    constraint :initial c { x inside {[1:9]}; }
    constraint :initial :final fin { x != 7; }
  endclass
  class B extends A;
    virtual function :extends int f(); return super.f() + 1; endfunction
    virtual function :extends :final int p(int k); return k * 2; endfunction
    virtual task :extends tk(); super.tk(); $display("B.tk"); endtask
    function int plain(); return 6; endfunction
    constraint :extends c { x inside {[5:8]}; }
    constraint own { x > 5; }
    extern virtual function :initial :final int e();
  endclass
  function int B::e(); return 99; endfunction
  class :final C extends B;
    function :extends int f(); return super.f() + 1; endfunction
    function int id(); return 30; endfunction
  endclass
  // the arguments of the base class constructor
  class P;
    typedef byte num_t;
    int a; string s; num_t n;
    function new(int a, string s = "dflt", num_t n = 3);
      this.a = a; this.s = s; this.n = n;
    endfunction
    virtual function void show(); $display("%0d %s %0d", a, s, n); endfunction
  endclass
  class Q extends P(default);
  endclass
  class R extends P;
    int extra;
    function new(int extra, default);
      super.new(default);
      this.extra = extra;
    endfunction
    virtual function void show(); super.show(); $display("extra %0d", extra); endfunction
  endclass
  class S extends R(default);
    int z;
    function new(default, int z = 8); this.z = z; endfunction
    virtual function void show(); super.show(); $display("z %0d", z); endfunction
  endclass
  class N; int v = 4; endclass
  class M extends N(default); endclass
  class G #(type T = int) extends P(default); T t; endclass
  initial begin
    static C c = new;
    static A a = c;
    static Q q = new(1);
    static Q q2 = new(1, .n(-2));
    static R r = new(9, 2, "two");
    static S s = new(7, 3, .z(1));
    static S s2 = new(7, 3, "x", 4);
    static M m = new;
    static G#(string) g = new(6, "g");
    $display("%0d %0d %0d %0d %0d %0d", a.f(), a.id(), a.p(4), a.plain(), c.plain(), c.e());
    a.tk();
    repeat (20) begin
      void'(c.randomize());
      if (!(c.x inside {6, 8})) $display("bad %0d", c.x);
    end
    q.show(); q2.show(); r.show(); s.show(); s2.show();
    $display("%0d", m.v);
    g.show();
  end
endmodule
