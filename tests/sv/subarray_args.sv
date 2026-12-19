// Sub-arrays, slices and elements of containers of fixed-size arrays as
// output, inout and ref arguments (copied in and out, but a sub-array or
// slice passed by ref is an alias); whole-array
// assignment from a sub-array or slice; containers whose elements are
// fixed-size arrays of reals.
module t;
  int m[2][4];
  int s[8];
  int q[$][4];
  int tmp[4];
  typedef real pair_t[2];
  real rq[$][2];
  pair_t d[];
  real am[int][3];
  real fa[2];
  real sum;

  task automatic set1(ref int x[4]);
    x[1] = x[0] + 5;
  endtask
  task automatic fill(output int x[4]);
    x = '{1, 2, 3, 4};
  endtask
  function automatic int bump(inout int x[4]);
    foreach (x[i]) x[i] += 10;
    return x[3];
  endfunction

  initial begin
    m[1][0] = 2;
    set1(m[1]);
    $display("%p", m);
    s[2] = 3;
    set1(s[2:5]);
    $display("%p", s);
    fill(s[4+:4]);
    $display("%p", s);
    q.push_back('{0, 0, 0, 0});
    q.push_back('{7, 7, 7, 7});
    fill(q[1]);
    $display("%p", q);
    $display("%0d %p", bump(q[0]), q);
    $display("%0d %p", bump(m[0]) + 1, m);

    tmp = m[1];
    $display("%p", tmp);
    tmp = s[1:4];
    $display("%p", tmp);

    rq.push_back('{1.5, 2.5});
    rq.push_back('{-3.25, 4.0});
    $display("%f %f %0d", rq[0][1], rq[1][0], rq.size());
    rq[1][1] = 7;
    rq[0][0] += 0.25;
    $display("%p", rq);
    fa = rq[1];
    $display("%p", fa);
    fa[0] = 9.5;
    rq.push_front(fa);
    $display("%p", rq);
    d = new[2];
    d[1] = '{1.0, 2.0};
    $display("%p %f", d, d[1][1] * 2);
    am[5] = '{1.0, 2.0, 3.0};
    sum = 0;
    foreach (am[k, j]) sum += am[k][j];
    $display("%f %p", sum, am);
    foreach (rq[i]) $display("%0d %f", i, rq[i][0]);
    $display("%f %0d", rq[2][1] / 2, $bits(pair_t));
  end
endmodule
