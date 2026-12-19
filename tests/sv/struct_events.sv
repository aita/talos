// Events inside unpacked structs (IEEE 1800-2017 15.5, 7.2): every event
// member of a struct variable, array element, container element, class
// property or automatic variable refers to its own event object; assigning
// a whole struct copies the event references (15.5.5: the events alias).
module t;
  typedef struct { int a; event e; } s_t;
  typedef struct { logic [3:0] x; s_t in; event ea[2]; } n_t;
  typedef struct { s_t p[2]; } w_t;
  class C;
    s_t s;
    n_t n;
    w_t w;
    s_t q[];
  endclass
  class Junk;
    int v;
  endclass
  s_t sv, sv2;
  s_t arr[3];
  n_t nv;
  s_t q[$];
  s_t d[];
  s_t m[int];
  C c;

  // an argument passed by value aliases the caller's event
  task automatic by_arg(input s_t s, string nm);
    @(s.e) $display("%s woke via argument at %0t", nm, $time);
  endtask

  // every call (also concurrent ones) gets its own events
  task automatic own(string nm, int dl);
    s_t loc;
    fork @(loc.e) $display("%s own event at %0t", nm, $time); join_none
    #(dl) -> loc.e;
    #1;
  endtask

  function automatic int count(int n);
    s_t l;
    if (n == 0) return 0;
    return count(n - 1) + (l.e != null);
  endfunction

  function automatic bit fresh_differs();
    s_t l1, l2;
    return l1.e != l2.e;
  endfunction

  initial begin
    c = new;
    q.push_back(sv2);
    q.push_back('{a: 5, e: null});
    d = new[3];
    c.q = new[2];
    m[3].a = 17;
    $display("distinct %0d %0d %0d %0d", sv.e != arr[0].e, arr[0].e != arr[1].e, nv.ea[0] != nv.ea[1], nv.in.e != nv.ea[0]);
    $display("non-null %0d %0d %0d %0d %0d", sv.e != null, nv.in.e != null, c.s.e != null, c.n.ea[1] != null, c.w.p[1].e != null);
    $display("containers %0d %0d %0d %0d", d[0].e != d[1].e, d[2].e != null, c.q[0].e != c.q[1].e, m[3].e != null);
    $display("queue %0d %0d", q[0].e == sv2.e, q[1].e == null);
    $display("functions %0d %0d", count(3), fresh_differs());
    fork
      @(sv.e) $display("sv.e at %0t", $time);
      wait (sv.e.triggered) $display("sv.e.triggered at %0t", $time);
      @(arr[1].e) $display("arr[1].e at %0t", $time);
      @(arr[2].e) $display("arr[2].e at %0t (never)", $time);
      @(nv.in.e) $display("nv.in.e at %0t", $time);
      @(nv.ea[1]) $display("nv.ea[1] at %0t", $time);
      @(c.s.e) $display("c.s.e at %0t", $time);
      @(c.n.ea[0]) $display("c.n.ea[0] at %0t", $time);
      @(c.w.p[1].e) $display("c.w.p[1].e at %0t", $time);
      @(q[0].e) $display("q[0].e at %0t", $time);
      @(d[1].e) $display("d[1].e at %0t", $time);
      wait (c.q[1].e.triggered) $display("c.q[1].e.triggered at %0t", $time);
      @(m[3].e) $display("m[3].e at %0t", $time);
      by_arg(d[2], "by_arg");
    join_none
    // many allocations: collections must keep the events alive
    for (int i = 0; i < 20000; i++) begin
      Junk j = new;
      j.v = i;
    end
    #1 -> sv.e;
    -> arr[1].e;
    #1 -> nv.in.e;
    -> nv.ea[1];
    #1 -> c.s.e;
    -> c.n.ea[0];
    -> c.w.p[1].e;
    #1 -> sv2.e;  // q[0] holds a copy of sv2: the same event
    -> d[1].e;
    #1 -> c.q[1].e;
    -> m[3].e;
    -> d[2].e;
    #1 fork own("A", 2); own("B", 3); join_none
    #4;
    for (int i = 0; i < 2; i++) begin
      fork
        automatic event fe;
        automatic int k = i;
        begin
          fork @(fe) $display("fork-local %0d at %0t", k, $time); join_none
          #(1 + k) -> fe;
        end
      join_none
    end
    #3;
    // whole-struct assignment: the events alias
    sv2 = sv;
    $display("alias %0d", sv2.e == sv.e);
    fork @(sv.e) $display("aliased sv.e at %0t", $time); join_none
    #1 -> sv2.e;
    #1 $finish;
  end
endmodule
