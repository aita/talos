// classes: properties, constructors with defaults, this, null, handle
// assignment and comparison, methods, static members, extern methods,
// shallow copy, handles in containers, %p printing
class Point;
  int x, y;
  static int count = 0;
  string tag = "pt";
  function new(int x = 0, int y = 0);
    this.x = x;
    this.y = y;
    count++;
  endfunction
  function int sum();
    return x + y;
  endfunction
  function void move(int dx, int dy);
    x += dx;
    y += dy;
  endfunction
  static function int get_count();
    return count;
  endfunction
  extern function Point mirrored();
  extern task show(input string pre = "P");
endclass

function Point Point::mirrored();
  Point p = new(y, x);
  return p;
endfunction

task Point::show(input string pre = "P");
  $display("%s(%0d,%0d)", pre, x, y);
endtask

class Node;
  int val;
  Node next;
  int q[$];
  function new(int v);
    val = v;
    next = null;
  endfunction
endclass

module top;
  Point a, b, c;
  Node head, n;
  Point arr[$];
  Point map[string];
  Point dyn[];
  int total;
  initial begin
    a = new(3, 4);
    b = new;
    $display("a=(%0d,%0d) sum=%0d b=(%0d,%0d)", a.x, a.y, a.sum(), b.x, b.y);
    $display("count=%0d %0d", Point::count, Point::get_count());
    c = a;
    c.move(1, 1);
    $display("a after move via c: %0d %0d same=%0d", a.x, a.y, a == c);
    c = new a;
    c.x = 100;
    $display("copy: a.x=%0d c.x=%0d same=%0d tag=%s", a.x, c.x, a == c, c.tag);
    b = a.mirrored();
    b.show();
    b.show("M");
    if (n == null) $display("n is null");
    head = null;
    for (int i = 0; i < 4; i++) begin
      n = new(i * 10);
      n.next = head;
      n.q.push_back(i);
      n.q.push_back(i + 1);
      head = n;
    end
    total = 0;
    for (n = head; n != null; n = n.next) begin
      total += n.val + n.q.size();
      $write("%0d:%0d ", n.val, n.q[$]);
    end
    $display("total=%0d", total);
    for (int i = 0; i < 3; i++) begin
      c = new(i, i * i);
      arr.push_back(c);
    end
    foreach (arr[i]) $write("%0d ", arr[i].sum());
    $display("");
    map["one"] = new(1, 1);
    map["two"] = arr[2];
    map["two"].x = 42;
    $display("arr[2].x=%0d map.size=%0d", arr[2].x, map.num());
    dyn = new[2];
    dyn[0] = a;
    $display("dyn0=%0d dyn1null=%0d", dyn[0].x, dyn[1] == null);
    $display("%p", a);
    $display("count=%0d", Point::count);
    $finish;
  end
endmodule
