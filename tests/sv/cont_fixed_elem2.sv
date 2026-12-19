// Containers of fixed-size unpacked arrays: multi-dimensional and struct /
// 4-state elements, subroutine arguments, array methods, nonblocking writes
module t;
  typedef int pair_t[2];
  typedef struct packed {bit [3:0] a; bit [3:0] b;} s_t;
  int m[$][2][3];
  int q[$][2];
  int d[][2];
  int bq[$:2][2];
  logic [3:0] lq[$][2];
  logic [3:0] lf[2];
  s_t sq[$][2];
  s_t ss[2];
  pair_t tq[$];
  int fa[3][2];
  int e[2];
  int g[2][3];

  function automatic int sum(int a[2]);
    return a[0] + a[1];
  endfunction
  function automatic int sumq(ref int x[$][2]);
    int s = 0;
    foreach (x[i, j]) s += x[i][j];
    return s;
  endfunction
  function automatic int sumd(int x[][2]);
    int s = 0;
    foreach (x[i, j]) s += x[i][j];
    return s;
  endfunction
  task automatic add(inout int x[$][2], input int a[2]);
    x.push_back(a);
  endtask
  task automatic tadd(ref pair_t x[$]);
    x.push_back('{5, 6});
  endtask
  function automatic pair_t mk(int a, int b);
    pair_t r;
    r[0] = a;
    r[1] = b;
    return r;
  endfunction

  initial begin
    // two unpacked dimensions inside the element
    m.push_back('{'{1, 2, 3}, '{4, 5, 6}});
    m[0][1][2] = 9;
    m[0][0] = '{0, 0, 0};
    $display("%p", m);
    m[0][1][0]++;
    m[0][1][1] += 5;
    $display("%p %0d %0d %0d", m, $size(m, 2), $size(m, 3), $unpacked_dimensions(m));
    foreach (m[i, j, k]) $write("%0d ", m[i][j][k]);
    $display();
    g = m[0];
    m.push_back(g);
    $display("%p", m);
    // arguments and results
    q = '{'{1, 2}, '{3, 4}};
    e = q[1];
    $display("%0d %0d %0d", sum(e), sum(q[0]), sumq(q));
    d = q;
    $display("%p %0d", d, sumd(q));
    add(q, e);
    tadd(tq);
    $display("%p %p", q, tq);
    e = mk(7, 8);
    q.push_back(mk(9, 10));
    $display("%p %p", e, q);
    // array methods
    q = '{'{1, 2}, '{3, 4}, '{1, 2}};
    begin
      int r[$][2];
      int ix[$];
      r = q.find(x) with (x[0] == 3);
      $display("%p", r);
      ix = q.find_index(x) with (x[1] == 2);
      $display("%p", ix);
      e = '{1, 2};
      r = q.find(x) with (x == e);
      $display("%p", r);
    end
    q.reverse();
    q.delete(1);
    $display("%p %p", q, q[0:0]);
    // 4-state and packed struct elements
    lq.push_back('{1, 2});
    lq[0][1] = 4'hx;
    $display("%p %b %p", lq, lq[0][1], lq[3]);
    lf = '{3, 4};
    lq.push_back(lf);
    $display("%p", lq);
    sq.push_back('{'{a: 1, b: 2}, '{a: 3, b: 4}});
    sq[0][1].a = 9;
    ss = sq[0];
    $display("%p %p", sq[0][1], ss);
    // bounded queue and fixed array to queue conversion
    fa = '{'{1, 2}, '{3, 4}, '{5, 6}};
    bq = fa;
    $display("%p", bq);
    bq = {fa, fa[0]};
    $display("%p", bq);
    // indexed and nonblocking writes
    q.delete();
    q.push_back('{1, 2});
    begin
      int idx = 0;
      q[idx][idx+1] = 11;
      q[0][0] <= 5;
      #1 $display("%p", q);
      q[0] <= '{8, 8};
      #1 $display("%p", q);
    end
  end
endmodule
