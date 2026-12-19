// unpacked structs holding containers: nesting, subroutine arguments, class
// properties, containers of such structs and array methods on members
module top;
  typedef struct {
    int id;
    int q[$];
  } inner_t;
  typedef struct {
    inner_t in;
    string names[$];
    int m[string];
    int qq[$][$];
    byte b;
  } outer_t;
  class C;
    outer_t o;
    inner_t arr[$];
  endclass
  function automatic inner_t mk(int n);
    inner_t r;
    r.id = n;
    for (int i = 0; i < n; i++) r.q.push_back(i * n);
    return r;
  endfunction
  function automatic int total(inner_t x);
    int s = 0;
    foreach (x.q[i]) s += x.q[i];
    x.q.delete();
    return s;
  endfunction
  task automatic grow(ref inner_t x, input int v);
    x.q.push_front(v);
  endtask
  outer_t o1, o2;
  inner_t a, b, arr[3];
  C c;
  initial begin
    a = mk(3);
    b = a;
    $display("%p %p", a, b);
    $display("total %0d, after %p", total(a), a);
    grow(b, 7);
    $display("%p %p", a, b);
    o1.in = a;
    o1.names = '{"x", "yy"};
    o1.m["k"] = 4;
    o1.qq.push_back('{1, 2});
    o1.qq[0].push_back(3);
    o1.qq.push_back('{});
    o2 = o1;
    o2.qq[0][1] = 20;
    o2.in.q.pop_back();
    $display("%p", o1);
    $display("%p", o2);
    $display("%0d %0d %0d", o1 == o2, o1.qq == o2.qq, o1.in.q.size());
    o2 = o1;
    $display("%0d %0d", o1 == o2, o1 !== o2);
    o1.m.delete("k");
    $display("%0d %0d %0d", o1 == o2, o2.m.exists("k"), o1.m.num());
    c = new;
    c.o = o2;
    c.o.names.push_back("z");
    c.arr.push_back(a);
    c.arr.push_back(mk(2));
    c.arr[0].q.push_back(100);
    $display("%p", c.o.names);
    $display("%p", c.arr);
    $display("%p", o2.names);
    arr[1] = mk(4);
    arr[2] = arr[1];
    arr[2].q.sort();
    arr[1].q.reverse();
    $display("%p", arr);
    $display("%0d", arr[1] == arr[2]);
    arr[1].q.sort();
    $display("%0d", arr[1] == arr[2]);
    $display("%p", arr[1].q.find(x) with (x > 4));
    $display("%0d", arr[1].q.sum());
    a.q = arr[1].q;
    a.q.insert(1, 55);
    $display("%p %p", a.q, arr[1].q[0:1]);
    a.q = {a.q, 9};
    $display("%p %0d", a.q, a.q[$]);
    b = '{id: 3, q: '{}};
    $display("%p", b);
  end
endmodule
