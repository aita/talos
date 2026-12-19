// Containers whose elements are fixed-size unpacked arrays
// (IEEE 1800-2017 7.4-7.10, 10.9, 10.10): queues, dynamic and associative arrays
module t;
  typedef int pair_t[2];
  int q[$][2];
  int d[][2];
  int a[string][2];
  pair_t tq[$];
  int e[2];
  int f[2];
  initial begin
    // queue methods with array elements
    e = '{1, 2};
    q.push_back(e);
    q.push_back('{3, 4});
    q.push_front('{0, 0});
    $display("%p size=%0d", q, q.size());
    q.insert(1, e);
    $display("%p", q);
    e = q.pop_back();
    f = q.pop_front();
    $display("%p %p %p", e, f, q);
    // whole-element and element access
    q[1][0] = 9;
    q[0] = '{7, 8};
    $display("%p %0d %0d", q, q[0][1], q[1][0]);
    f = q[1];
    $display("%p", f);
    q.push_back(f);
    q.push_back('{5, 5});
    $display("%p", q);
    // patterns and concatenations
    q = '{'{1, 2}, '{3, 4}};
    q = {q, '{5, 6}};
    $display("%p", q);
    q = {'{9, 9}, q, e};
    $display("%p", q);
    q = {f, f};
    $display("%p", q);
    // dynamic array
    d = new[2];
    d[0] = '{7, 8};
    d[1][1] = 3;
    $display("%p %0d", d, d.size());
    d = '{'{1, 2}, '{3, 4}};
    $display("%p", d);
    d = new[3](d);
    $display("%p", d);
    // associative array
    a["x"] = '{1, 2};
    a["y"][1] = 5;
    $display("%p %0d", a, a.num());
    e = a["x"];
    a["z"] = e;
    foreach (a[k]) $display("%s %p", k, a[k]);
    // typedef'd element type
    tq.push_back('{5, 6});
    tq.push_front(e);
    $display("%p", tq);
    // equality
    q = '{'{1, 2}, '{3, 4}, '{1, 2}};
    if (q[0] == q[2]) $display("q0==q2");
    if (q[0] != q[1]) $display("q0!=q1");
    e = '{3, 4};
    if (q[1] == e) $display("q1==e");
    if (e == q[0]) $display("e==q0"); else $display("e!=q0");
    // foreach and queries
    foreach (q[i, j]) $write("%0d ", q[i][j]);
    $display();
    $display("%0d %0d %0d %0d", $size(q), $size(q, 2), $dimensions(q), $unpacked_dimensions(q));
    $display("%0d %0d", $high(q), $high(q, 2));
    // %p of an element and of a bounded queue
    $display("%p %p", q[1], q[$]);
  end
endmodule
