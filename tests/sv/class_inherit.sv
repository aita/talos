// inheritance: extends, super.new, super.m(), virtual methods and dynamic
// dispatch, pure virtual / virtual classes, $cast, protected/local,
// typedef class, parameterized classes, class-scope typedefs and parameters
typedef class Dog;

virtual class Animal;
  protected string name;
  local int secret = 7;
  static int made = 0;
  function new(string n);
    name = n;
    made++;
  endfunction
  pure virtual function string sound();
  virtual function string describe();
    return {name, " says ", sound()};
  endfunction
  function string kind();
    return "animal";
  endfunction
  function int get_secret();
    return secret;
  endfunction
endclass

class Dog extends Animal;
  int tricks;
  function new(string n, int t = 1);
    super.new(n);
    tricks = t;
  endfunction
  virtual function string sound();
    return "woof";
  endfunction
  function string kind();
    return "dog";
  endfunction
endclass

class Puppy extends Dog;
  function new(string n);
    super.new(n, 0);
  endfunction
  virtual function string sound();
    return {"small ", super.sound()};
  endfunction
  virtual function string describe();
    return {"(puppy) ", super.describe()};
  endfunction
endclass

class Cat extends Animal;
  function new();
    super.new("cat");
  endfunction
  virtual function string sound();
    return "meow";
  endfunction
endclass

class Stack #(type T = int, int DEPTH = 4);
  typedef T elem_t;
  localparam int LIMIT = DEPTH * 2;
  T items[$];
  function bit push(T x);
    if (items.size() >= DEPTH) return 0;
    items.push_back(x);
    return 1;
  endfunction
  function T pop();
    return items.pop_back();
  endfunction
  function int depth();
    return DEPTH;
  endfunction
endclass

class Base;
  int v = 1;
  virtual task run(output int r);
    #1 r = v;
  endtask
  function int get();
    return v;
  endfunction
endclass

class Derived extends Base;
  int v = 2;  // shadows Base::v
  virtual task run(output int r);
    #2 r = v * 10 + super.get();
  endtask
endclass

module top;
  Animal zoo[$];
  Animal a;
  Dog d, d2;
  Puppy p;
  Cat c;
  Stack #(byte) sb;
  Stack #(.T(string), .DEPTH(2)) ss;
  Stack si;
  Base b;
  Derived dv;
  int r;
  typedef enum {RED, GREEN, BLUE} color_t;
  color_t col;
  int ok;
  initial begin
    d = new("rex", 3);
    p = new("bit");
    c = new;
    zoo.push_back(d);
    zoo.push_back(p);
    zoo.push_back(c);
    foreach (zoo[i]) $display("%s / %s", zoo[i].describe(), zoo[i].kind());
    $display("made=%0d secret=%0d tricks=%0d", Animal::made, d.get_secret(), d.tricks);
    a = p;
    ok = $cast(d2, a);
    $display("cast puppy->dog ok=%0d %s", ok, d2.sound());
    a = c;
    ok = $cast(d2, a);
    $display("cast cat->dog ok=%0d", ok);
    $cast(d, zoo[0]);
    $display("task cast %s", d.kind());
    ok = $cast(col, 1);
    $display("enum cast ok=%0d col=%s", ok, col.name());
    ok = $cast(col, 5);
    $display("enum cast bad ok=%0d col=%s", ok, col.name());
    sb = new;
    for (int i = 0; i < 6; i++) $write("%0d", sb.push(8'(i * 50)));
    $display(" depth=%0d pop=%0d limit=%0d", sb.depth(), sb.pop(), sb.LIMIT);
    ss = new;
    void'(ss.push("hello"));
    void'(ss.push("world"));
    ok = ss.push("x");
    $write("ss: %0d", ok);
    $write(" %s", ss.pop());
    $display(" %s", ss.pop());
    si = new;
    void'(si.push(-5));
    $display("si: %0d depth=%0d", si.pop(), si.depth());
    b = new;
    dv = new;
    b.run(r);
    $display("t=%0t base run r=%0d", $time, r);
    b = dv;
    b.run(r);
    $display("t=%0t derived run r=%0d b.v=%0d dv.v=%0d", $time, r, b.v, dv.v);
    $finish;
  end
endmodule
