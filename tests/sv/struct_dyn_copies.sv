// Copies of structs holding containers (see struct_dyn_inplace.sv): the
// return variable of a static function, output arguments, queues of
// structs passed by value, nested containers of structs, task arguments.
module t;
  typedef struct { int id; int q[$]; } e_t;
  typedef struct { e_t inner[$]; int qq[$][$]; } o_t;
  e_t g;
  e_t qs[$];
  o_t o, o2;

  function e_t sf(int k);
    // static function: its return variable keeps its value between calls
    if (k == 0) sf = g;
    sf.q.push_back(k);
  endfunction

  function automatic void outf(output e_t x, input e_t y);
    x = y;
    x.q.push_back(99);
  endfunction

  function automatic void modq(e_t qv[$]);
    qv[0].q.push_back(5);
    $display("in modq: %p", qv[0].q);
  endfunction

  task automatic tk(input e_t x, int d);
    #d;
    x.q.push_back(d);
    $display("tk %0d: %p", d, x.q);
  endtask

  initial begin
    e_t a, b, c;
    g.q = '{1, 2};
    a = sf(0);
    b = sf(1);
    c = sf(2);
    $display("A: %p %p %p %p", g.q, a.q, b.q, c.q);
    outf(a, g);
    $display("B: %p %p", a.q, g.q);
    qs.push_back(g);
    qs.push_back(g);
    foreach (qs[i]) qs[i].q.push_back(i + 10);
    modq(qs);
    $display("C: %p %p %p", qs[0].q, qs[1].q, g.q);
    o.inner.push_back(g);
    o.inner[0].q.push_back(3);
    o2 = o;
    o.inner[0].q.push_back(4);
    o2.inner[0].id = 8;
    $display("D0: %p | %p | %0d %0d", o.inner[0].q, o2.inner[0].q, o.inner[0].id, o2.inner[0].id);
    o.qq.push_back('{1});
    o.qq[0].push_back(2);
    o2 = o;
    o.qq[0].push_back(3);
    $display("D: %p | %p | %p | %p | %p", g.q, o.inner[0].q, o2.inner[0].q, o.qq, o2.qq);
    fork
      tk(g, 2);
      tk(g, 1);
    join
    g.q.push_back(6);
    $display("E: %p", g.q);
  end
endmodule
