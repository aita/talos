// nonblocking (and intra-assignment delayed) assignment of whole dynamic
// arrays, queues and associative arrays: the value is taken when the
// statement runs, the target is updated in the NBA region
module top;
  int q[$], q2[$], d[], qa[2][$];
  int qq[$][$];
  int m[string];
  typedef struct { int q[$]; } s_t;
  s_t s;
  class C; int q[$]; endclass
  C c;
  initial begin
    c = new;
    q = '{1, 2};
    q2 = '{7, 8, 9};
    qq = '{'{1}, '{2}};
    #1;
    q <= q2;
    d <= '{4, 5};
    qa[1] <= '{3};
    qq[1] <= q2;
    m <= '{"a": 1};
    s.q <= q;
    c.q <= '{6};
    q2 = '{0};
    $display("before %p %p %p %p %p %p %p", q, d, qa, qq, m, s, c.q);
    #0;
    $display("after #0 %p", q);
    #1;
    $display("after %p %p %p %p %p %p %p q2=%p", q, d, qa, qq, m, s, c.q, q2);
    q <= #2 '{5, 5};
    q2 = #1 q;
    $display("%0t %p %p", $time, q, q2);
    #2 $display("%0t %p", $time, q);
  end
  initial #1 forever @(q) $display("%0t change q size %0d", $time, q.size());
endmodule
