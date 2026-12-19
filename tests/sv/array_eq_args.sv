// whole unpacked array equality (fixed, dynamic, queue, associative) and
// unpacked arrays as subroutine arguments (input / output / inout / ref)
// (the `x eq` line is x per IEEE 1800 11.4.5; two-state Verilator prints 1)
module t;
  int a[4], b[4];
  int c[2][3], d[1:2][3:1];
  logic [7:0] lx[2], ly[2];
  real ra[2], rb[2];
  string sa[2], sb[2];
  int da[], db[];
  int q1[$], q2[$];
  int aa[string], ab[string];
  byte bq[$];
  int g[3];
  int seen;

  class C;
    int v[3];
    function int total(int x[3]);
      total = 0;
      foreach (x[i]) total += x[i];
    endfunction
    function void set(int x[3]);
      foreach (x[i]) v[i] = x[i];
    endfunction
  endclass

  function automatic int sum(int x[4]);
    int s = 0;
    foreach (x[i]) s += x[i];
    x[0] = 100; // input: a local copy
    return s;
  endfunction
  function automatic int sum2(int x[2][3]);
    int s = 0;
    foreach (x[i, j]) s += x[i][j] * (i + 1);
    return s;
  endfunction
  function automatic void fill(output int x[4], input int v);
    foreach (x[i]) x[i] = v + i;
  endfunction
  function automatic void inc(inout int x[4]);
    foreach (x[i]) x[i]++;
  endfunction
  function automatic void bump(ref int x[4]);
    x[3] += 1000;
  endfunction
  function automatic int dsum(int x[]);
    int s = 0;
    foreach (x[i]) s += x[i];
    return s;
  endfunction
  function automatic void qpush(ref int q[$], input int v);
    q.push_back(v);
  endfunction
  function automatic int acount(int m[string]);
    return m.num();
  endfunction
  function automatic void aset(ref int m[string]);
    m["z"] = 9;
  endfunction
  function automatic int rec(int x[4], int n);
    // recursion: every activation has its own copy of the array formal
    if (n == 0) return x[0] + x[1] + x[2] + x[3];
    x[n - 1] = x[n - 1] * 2;
    return rec(x, n - 1) + x[0];
  endfunction
  task automatic slow_fill(output int x[3], input int v);
    #2 foreach (x[i]) x[i] = v * (i + 1);
  endtask
  task automatic tq(input int q[$], output int n);
    #1 n = q.size();
  endtask

  always @(g[1]) seen++;

  initial begin
    int n;
    C o;
    foreach (a[i]) begin a[i] = i; b[i] = i; end
    $display("fixed eq %0d ne %0d ceq %0d cne %0d", a == b, a != b, a === b, a !== b);
    b[2] = 7;
    $display("fixed eq %0d ne %0d ceq %0d cne %0d", a == b, a != b, a === b, a !== b);
    foreach (c[i, j]) c[i][j] = i + j;
    foreach (d[i, j]) d[i][j] = (i - 1) + (3 - j);
    $display("2d eq %0d", c == d);
    d[2][1] = 0;
    $display("2d eq %0d row0 %0d row1 %0d", c == d, c[0] == d[1], c[1] != d[2]);
    lx[0] = 8'h1x; lx[1] = 8'h22; ly[0] = 8'h1x; ly[1] = 8'h22;
    $display("x eq %b ceq %b", lx == ly, lx === ly);
    ly[1] = 8'h23;
    $display("x eq %b ceq %b", lx == ly, lx === ly);
    ra[0] = 1.5; ra[1] = 2.0; rb[0] = 1.5; rb[1] = 2.0;
    sa[0] = "ab"; sa[1] = "c"; sb[0] = "ab"; sb[1] = "c";
    $display("real %0d string %0d", ra == rb, sa == sb);
    sb[1] = "d";
    $display("string %0d", sa == sb);
    da = '{1, 2, 3}; db = '{1, 2, 3};
    $display("dyn %0d", da == db);
    db = '{1, 2};
    $display("dyn %0d %0d", da == db, da != db);
    q1 = {1, 2}; q2 = {1, 2};
    $display("queue %0d", q1 == q2);
    q2.push_back(3);
    $display("queue %0d", q1 == q2);
    q2 = {0, 1};
    $display("queue %0d", q1 == q2);
    bq = {1, 2};
    $display("mixed %0d", q1 == bq);
    da = '{0, 1, 2, 3};
    $display("fixed-dyn %0d %0d", a == da, da != a);
    aa["a"] = 1; ab["a"] = 1;
    $display("assoc %0d", aa == ab);
    ab["b"] = 2;
    $display("assoc %0d", aa == ab);
    aa["c"] = 2;
    $display("assoc %0d", aa == ab);
    b[2] = 2;
    $display("sum %0d a0 %0d sum2 %0d dsum %0d", sum(a), a[0], sum2(c), dsum(da));
    fill(a, 10);
    $display("fill %0d %0d %0d %0d", a[0], a[1], a[2], a[3]);
    inc(a);
    $display("inc %0d %0d %0d %0d", a[0], a[1], a[2], a[3]);
    bump(a);
    $display("bump %0d", a[3]);
    $display("rec %0d a %0d %0d", rec(a, 4), a[0], a[3]);
    qpush(q1, 5);
    $display("qpush %0d %0d", q1.size(), q1[2]);
    tq(q1, n);
    $display("tq %0d at %0t", n, $time);
    $display("acount %0d", acount(ab));
    aset(ab);
    $display("acount %0d", acount(ab));
    slow_fill(g, 3);
    $display("slow_fill %0d %0d %0d at %0t", g[0], g[1], g[2], $time);
    o = new;
    o.set(g);
    $display("method %0d %0d", o.total(g), o.v[2]);
    #1 $display("seen %0d", seen);
  end
endmodule
