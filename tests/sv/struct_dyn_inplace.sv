// Containers held by members of unpacked structs are changed in place
// (linear time) while every copy of the struct stays independent:
// assignment, arguments, return values, nonblocking assignments, $cast,
// equality, structs in queues, arrays and associative arrays, class
// properties and shallow copies, mailboxes and nested structs.
module t;
  typedef struct { int id; int q[$]; int m[string]; } tr_t;
  typedef struct { tr_t a; int d[]; } nest_t;
  class C;
    tr_t s;
  endclass
  tr_t s, t2, t3, n1;
  tr_t qs[$], qs2[$];
  tr_t arr[2], arr2[2];
  tr_t am[int];
  nest_t ns, ns2;
  mailbox #(tr_t) mb = new;
  C c1, c2;

  function automatic tr_t addone(tr_t x);
    x.q.push_back(100);
    x.m["f"] = 1;
    return x;
  endfunction

  function automatic void bump(ref tr_t x);
    x.q.push_back(7);
  endfunction

  function automatic int sum(tr_t x);
    int r = 0;
    foreach (x.q[i]) r += x.q[i];
    x.q.delete();
    return r;
  endfunction

  initial begin
    for (int i = 0; i < 5; i++) s.q.push_back(i);
    s.m["a"] = 1;
    t2 = s;
    s.q.push_back(5);
    t2.q[0] = 42;
    $display("1: %p | %p", s.q, t2.q);
    t3 = addone(s);
    $display("2: %p | %p | %0d %0d", s.q, t3.q, s.m.num(), t3.m.num());
    bump(s);
    $display("3: %p", s.q);
    $display("4: %0d %p", sum(s), s.q);
    // NBA keeps the value at the time of the assignment
    n1 <= s;
    s.q.push_back(8);
    #1 $display("5: %p | %p", n1.q, s.q);
    // $cast and equality
    void'($cast(t2, s));
    $display("6: %0d", t2 == s);
    s.q[0] = -1;
    $display("7: %0d %0d", t2 == s, t2.q[0]);
    t2.q[0] = -1;
    $display("8: %0d", t2 == s);
    // structs in queues
    qs.push_back(s);
    s.q.push_back(9);
    qs[0].q.push_back(10);
    $display("9: %p | %p", s.q, qs[0].q);
    qs2 = qs;
    qs[0].q.push_back(11);
    qs2[0].m["z"] = 3;
    $display("10: %p | %p | %0d %0d", qs[0].q, qs2[0].q, qs[0].m.num(), qs2[0].m.num());
    t3 = qs[0];
    qs[0].q.delete(0);
    $display("11: %p | %p", t3.q, qs[0].q);
    // arrays of structs
    arr[0] = s;
    arr[0].q.push_back(12);
    arr2 = arr;
    arr[0].q.push_back(13);
    arr2[0].q[0] = 77;
    $display("12: %p | %p | %p", s.q, arr[0].q, arr2[0].q);
    am[3] = s;
    am[3].q.push_back(14);
    $display("13: %p | %p", s.q.size(), am[3].q.size());
    // class properties
    c1 = new;
    c1.s.q.push_back(1);
    c1.s.q.push_back(2);
    c2 = new c1;
    c2.s.q.push_back(3);
    c1.s.q[0] = 9;
    $display("14: %p | %p", c1.s.q, c2.s.q);
    // mailbox
    mb.put(s);
    s.q.push_back(15);
    begin
      tr_t g;
      mb.get(g);
      g.q.push_back(16);
      $display("15: %0d %0d", g.q.size(), s.q.size());
    end
    // nested structs
    ns.a = s;
    ns.a.q.push_back(17);
    ns.d = '{1, 2};
    ns2 = ns;
    ns.a.q.push_back(18);
    ns.d[0] = 5;
    ns2.a.m["n"] = 1;
    $display("16: %0d %0d %p %p %0d %0d", ns.a.q.size(), ns2.a.q.size(), ns.d, ns2.d, ns.a.m.num(), ns2.a.m.num());
    // a large container built element by element through members (each
    // write copying the container would take quadratic time)
    for (int i = 0; i < 100000; i++) s.q.push_back(i);
    for (int i = 0; i < 100000; i++) qs[0].m[$sformatf("%0d", i % 1000)] = i;
    for (int i = 0; i < 100000; i++) c1.s.q[i % 2] += 1;
    for (int i = 0; i < 100000; i++) am[3].q.push_front(i);
    $display("19: %0d %0d %0d %0d %0d", s.q.size(), qs[0].m.num(), c1.s.q[0], c1.s.q[1], am[3].q[0]);
  end
endmodule
