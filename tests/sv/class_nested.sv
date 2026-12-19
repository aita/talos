// nested classes (Outer::Inner, outer parameters and types visible inside),
// `extends Base(args)` constructor arguments, local / protected members
// used where they are visible (Verilator 5.020: class within class unsupported)
class Outer;
  typedef enum {A, B, C} kind_e;
  localparam int N = 3;
  class Inner;
    kind_e k;
    int vals[N];
    function new(kind_e k); this.k = k; foreach (vals[i]) vals[i] = i * 10; endfunction
    function string show(); return $sformatf("%s %p", k.name(), vals); endfunction
  endclass
  Inner in1;
  function new(); in1 = new(B); endfunction
endclass
class Base;
  int a; string s;
  function new(int a, string s = "dflt"); this.a = a; this.s = s; endfunction
endclass
class D1 extends Base(5);
  int b = 1;
endclass
class D2 extends Base(7, "seven");
  function new(); b2 = a * 2; endfunction
  int b2;
endclass
class D3 extends D2;
endclass
class A;
  local int secret = 1;
  protected int prot = 2;
  int pub = 3;
  local function int lf(); return secret * 10; endfunction
  protected function int pf(); return prot * 10; endfunction
  function int peek(A other); return other.secret + other.lf(); endfunction
  protected function new(); endfunction
  static function A make(); A a = new; return a; endfunction
  class N; function int f(A a); return a.secret; endfunction endclass
endclass
class AB extends A;
  function int get(); return prot + pf() + pub; endfunction
  function int get2(AB o); return o.prot; endfunction
  static function AB mk(); AB b = new; return b; endfunction
endclass
module t;
  Outer o;
  Outer::Inner i2;
  D1 d1; D2 d2; D3 d3;
  initial begin
    A a; AB b; A::N n;
    o = new;
    $display("%s", o.in1.show());
    i2 = new(Outer::C);
    $display("%s", i2.show());
    d1 = new; $display("d1 %0d %s %0d", d1.a, d1.s, d1.b);
    d2 = new; $display("d2 %0d %s %0d", d2.a, d2.s, d2.b2);
    d3 = new; $display("d3 %0d %s %0d", d3.a, d3.s, d3.b2);
    a = A::make(); b = AB::mk(); n = new;
    $display("%0d %0d %0d %0d %0d", a.pub, a.peek(b), b.get(), b.get2(b), n.f(a));
  end
endmodule
