// typed constructor calls (IEEE 1800-2017 8.8): C::new, C#(...)::new(args)
// create an object of the named class, which may be derived from the type
// of the target
package pk;
  class pc;
    int v;
    function new(int x = 1); v = x; endfunction
  endclass
endpackage
module top;
  class base;
    int s = 2;
    function new(int def = 3); s = def; endfunction
    virtual function string name(); return "base"; endfunction
  endclass
  class derived extends base;
    int a;
    function new(int def = 42);
      super.new(def + 3);
      a = def;
    endfunction
    virtual function string name(); return "derived"; endfunction
  endclass
  class param #(int t = 12) extends base;
    int a;
    function new(int def = 42);
      super.new(def + 3);
      a = def - t;
    endfunction
    virtual function string name(); return $sformatf("param#(%0d)", t); endfunction
  endclass
  class holder #(type T = base);
    T obj;
    function new(); obj = T::new; endfunction
  endclass
  base b;
  derived d;
  pk::pc p;
  holder #(derived) h;
  initial begin
    b = derived::new;
    $display("%s %0d", b.name(), b.s);
    b = derived::new(7);
    $display("%s %0d", b.name(), b.s);
    b = param#(.t(23))::new(.def(41));
    $display("%s %0d", b.name(), b.s);
    d = derived::new();
    $display("%s %0d %0d", d.name(), d.s, d.a);
    p = pk::pc::new(9);
    $display("%0d", p.v);
    h = new;
    $display("%s %0d", h.obj.name(), h.obj.s);
  end
endmodule
