// classes: packages, arrays and structs as properties, recursion, output
// arguments, chained member access, handles as arguments, array locator
// methods on queues of objects, static methods through objects
package shapes;
  typedef struct packed { bit [7:0] r, g, b; } rgb_t;
  class Shape;
    rgb_t color;
    int pts[4];
    static int nshapes;
    function new();
      nshapes++;
      foreach (pts[i]) pts[i] = i * i;
    endfunction
    virtual function int area();
      return 0;
    endfunction
    function int perimeter_sum();
      int s = 0;
      foreach (pts[i]) s += pts[i];
      return s;
    endfunction
    static function int total();
      return nshapes;
    endfunction
  endclass
  class Rect extends Shape;
    int w, h;
    function new(int w, int h);
      super.new();
      this.w = w;
      this.h = h;
    endfunction
    virtual function int area();
      return w * h;
    endfunction
  endclass
endpackage

import shapes::*;

class Tree;
  int key;
  Tree left, right;
  function new(int k);
    key = k;
  endfunction
  function void insert(int k);
    if (k < key) begin
      if (left == null) left = new(k);
      else left.insert(k);
    end else begin
      if (right == null) right = new(k);
      else right.insert(k);
    end
  endfunction
  function int count();
    return 1 + (left == null ? 0 : left.count()) + (right == null ? 0 : right.count());
  endfunction
  function void inorder(ref int q[$]);
    if (left != null) left.inorder(q);
    q.push_back(key);
    if (right != null) right.inorder(q);
  endfunction
  task minmax(output int mn, output int mx);
    Tree t = this;
    while (t.left != null) t = t.left;
    mn = t.key;
    t = this;
    while (t.right != null) t = t.right;
    mx = t.key;
  endtask
endclass

class Item;
  int id;
  int prio;
  function new(int i, int p);
    id = i;
    prio = p;
  endfunction
endclass

class Holder;
  Item it;
  Holder inner;
endclass

module top;
  Rect r;
  Shape s;
  Tree t;
  int q[$];
  int mn, mx;
  Item items[$];
  Item found[$];
  Item tmp;
  Holder h;
  function automatic void bump(Item x, int by);
    x.prio += by;
  endfunction
  function automatic Item make(int i);
    Item x = new(i, 100 - i);
    return x;
  endfunction
  initial begin
    r = new(3, 5);
    r.color = '{r: 8'd10, g: 8'd20, b: 8'd30};
    r.color.g = 99;
    r.pts[2] = 40;
    s = r;
    $display("area=%0d sum=%0d g=%0d color=%h total=%0d %0d", s.area(), s.perimeter_sum(), s.color.g, r.color, Shape::total(), s.total());
    t = new(50);
    t.insert(30); t.insert(70); t.insert(20); t.insert(40);
    t.insert(60); t.insert(80); t.insert(35);
    t.inorder(q);
    t.minmax(mn, mx);
    $display("count=%0d inorder=%p min=%0d max=%0d", t.count(), q, mn, mx);
    $display("deep: %0d %0d", t.left.right.left.key, t.right.left.key);
    for (int i = 0; i < 6; i++) items.push_back(make(i));
    bump(items[2], 50);
    found = items.find(x) with (x.prio > 96);
    $display("found %0d: %0d %0d %0d", found.size(), found[0].id, found[1].id, found[2].id);
    found = items.find_first(x) with (x.id == 4);
    $display("first id4 prio=%0d", found[0].prio);
    items.sort(x) with (x.prio);
    foreach (items[i]) $write("%0d ", items[i].id);
    $display("");
    h = new;
    h.inner = new;
    h.inner.it = make(7);
    h.inner.it.prio = 1234;
    tmp = h.inner.it;
    $display("chain %0d %0d", tmp.prio, h.inner.it.id);
    $display("make().id=%0d", make(9).id);
    $finish;
  end
endmodule
