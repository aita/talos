// (hand-checked against IEEE 1800-2017 15.5.5; Verilator 5.020 and Icarus 12
// do not support event arrays / queues of events)
// Events are handles of synchronization objects: copying an event (into a
// queue, an array, a class property, another event variable, a task
// argument) makes both names refer to the same object, so a trigger through
// either name wakes the waiters of both and `.triggered` is shared.
// Assigning null detaches a name; comparisons compare the objects.
class Holder;
  event pe;
  event pq[$];
  function new(event e); pe = e; endfunction
endclass
module t;
  event e[2];
  event q[$];
  event d[];
  event a, b, c, n;
  event m[int];
  Holder h;
  task automatic waiter(event x, string s);
    @(x) $display("%0t %s woke", $time, s);
  endtask
  initial begin
    q.push_back(e[0]);
    d = new[2];
    d[1] = e[1];
    m[7] = a;
    h = new(e[1]);
    h.pq.push_back(a);
    fork
      begin @(q[0]); $display("%0t q[0] woke", $time); end
      begin @(e[0]); $display("%0t e[0] woke", $time); end
      begin @(d[1]); $display("%0t d[1] woke", $time); end
      begin @(h.pe); $display("%0t h.pe woke", $time); end
      begin wait (q[0].triggered); $display("%0t q[0].triggered", $time); end
      waiter(e[1], "task arg e[1]");
    join_none
    #1 -> e[0];   // wakes q[0], e[0], q[0].triggered
    #1 -> q[0];   // nobody left waiting on it
    #1 -> h.pe;   // wakes d[1], h.pe, task arg (all e[1])
    #1 $display("%0d %0d %0d %0d", q[0] == e[0], d[1] == e[1], d[0] == e[1], h.pe == e[1]);
    // scalar events: b = a merges them
    b = a;
    fork
      begin @(a); $display("%0t a woke", $time); end
      begin @(b); $display("%0t b woke", $time); end
      begin @(m[7]); $display("%0t m[7] woke", $time); end
      begin @(h.pq[0]); $display("%0t h.pq[0] woke", $time); end
    join_none
    #1 -> b;
    #0 $display("%0t a.triggered=%0d b.triggered=%0d c.triggered=%0d", $time, a.triggered, b.triggered, c.triggered);
    $display("%0d %0d %0d", a == b, a != c, b == m[7]);
    // a wait binds to the object at the time it starts: assigning the
    // variable later does not affect it
    fork
      begin @(c); $display("%0t c (old object) woke", $time); end
    join_none
    #1 c = a;
    #1 -> c;      // the new object of c: the waiter on the old one stays
    #1 -> a;
    // null
    n = null;
    $display("%0d %0d", n == null, a == null);
    fork
      begin @(n); $display("%0t n woke", $time); end
    join_none
    #1 -> n;      // no effect
    q[0] = null;
    fork
      begin @(e[0]); $display("%0t e[0] woke again", $time); end
    join_none
    #1 -> q[0];   // q[0] no longer refers to e[0]
    #1 -> e[0];
    // ->> triggers in the NBA region
    fork
      begin @(b); $display("%0t b woke (nb)", $time); end
    join_none
    #1 ->> a;
    #0 $display("%0t after ->>: a.triggered=%0d", $time, a.triggered);
    #1 ->> #2 b;
    #1 $display("%0t pending", $time);
    fork
      begin @(a); $display("%0t a woke (nb #2)", $time); end
    join_none
    #3 $display("%0t done", $time);
  end
endmodule
