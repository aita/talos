// unpacked structs with dynamic array, queue and associative array members
// (IEEE 1800-2017 7.2): value semantics on copy, compare, assignment
// patterns and %p
module top;
  typedef struct {
    byte B;
    int I[*];
  } Unpkt;
  int arr [ Unpkt ];
  typedef struct {
    int id;
    int q[$];
    string tag;
    int d[];
  } pkt_t;
  pkt_t a, b;
  pkt_t pq[$];
  initial begin
    a.id = 1;
    a.q.push_back(10);
    a.q.push_back(20);
    a.d = new[3];
    a.d[1] = 5;
    a.tag = "x";
    b = a;
    b.q.push_back(30);
    b.q[0] = 11;
    $display("%0d %0d %0d", a.q.size(), b.q.size(), a.q[0]);
    $display("%p", a);
    $display("%p", b);
    $display("eq %0d %0d", a == b, a != b);
    b.q = a.q;
    $display("eq %0d", a == b);
    pq.push_back(a);
    pq.push_back(b);
    pq[1].q.push_back(99);
    $display("%p", pq);
    $display("%0d", pq[0] == pq[1]);
    foreach (a.q[i]) $display("q[%0d]=%0d", i, a.q[i]);
    a = '{id: 5, q: '{1,2,3}, tag: "t", d: '{7}};
    $display("%p", a);
    // 4-state members: == is x when they are unknown, === compares x bits
    begin
      typedef struct { logic [3:0] l; int q[$]; } m_t;
      m_t x1, x2;
      x1.q = '{1};
      x2.q = '{1};
      $display("%b %b %b", x1 == x2, x1 === x2, x1 !== x2);
      x1.l = 3;
      $display("%b %b", x1 == x2, x1 === x2);
      x2.l = 3;
      x2.q[0] = 2;
      $display("%b %b %p", x1 == x2, x1 != x2, x2);
    end
  end
endmodule
