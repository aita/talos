// interface classes (IEEE 1800-2017 8.26): implements, interface classes
// extending interface classes, abstract base classes, parameterized
// implementations, $cast between class and interface handles, tasks called
// through an interface handle (Verilator 5.020 fails to compile this)
interface class Shape;
  pure virtual function int area();
  pure virtual function string name();
endclass
interface class Printable;
  pure virtual function void print();
endclass
interface class Named extends Printable;
  typedef int id_t;
  pure virtual function id_t id();
endclass
virtual class Base;
  int k;
  function new(int k); this.k = k; endfunction
  pure virtual function string name();
endclass
class Rect extends Base implements Shape, Named;
  int w, h;
  function new(int w, int h); super.new(7); this.w = w; this.h = h; endfunction
  virtual function int area(); return w*h; endfunction
  virtual function string name(); return "rect"; endfunction
  virtual function void print(); $display("Rect %0dx%0d k=%0d", w, h, k); endfunction
  virtual function Named::id_t id(); return 42; endfunction
endclass
class Square extends Rect;
  function new(int s); super.new(s, s); endfunction
  virtual function string name(); return "square"; endfunction
endclass
class Circle implements Shape;
  int r;
  function new(int r); this.r = r; endfunction
  virtual function int area(); return 3*r*r; endfunction
  virtual function string name(); return "circle"; endfunction
endclass
class Holder #(type T = int) implements Printable;
  T v;
  virtual function void print(); $display("holder %0d", v); endfunction
endclass
interface class Runner;
  pure virtual task run(int n, output int r);
endclass
class Slow implements Runner;
  virtual task run(int n, output int r); #n; r = n * 2; endtask
endclass
module t;
  Shape s[$];
  Printable p;
  Named n;
  Rect r;
  Circle c;
  Holder #(byte) hb;
  initial begin
    Square sq;
    r = new(2, 3);
    sq = new(4);
    c = new(5);
    s.push_back(r); s.push_back(sq); s.push_back(c);
    foreach (s[i]) $display("%s area %0d", s[i].name(), s[i].area());
    p = r; p.print();
    n = sq; n.print(); $display("id %0d", n.id());
    p = n; p.print();
    if ($cast(r, s[1])) $display("cast to Rect ok: %s", r.name());
    if (!$cast(r, s[2])) $display("circle is not a Rect");
    if ($cast(n, s[0])) $display("shape is Named: %0d", n.id());
    if (!$cast(n, s[2])) $display("circle is not Named");
    if ($cast(c, s[2])) $display("back to circle r=%0d", c.r);
    hb = new; hb.v = 5; p = hb; p.print();
    begin Slow sl = new; Runner rn = sl; int res; rn.run(5, res); $display("%0t run %0d", $time, res); end
    p = null;
    if (p == null) $display("null iface");
  end
endmodule
