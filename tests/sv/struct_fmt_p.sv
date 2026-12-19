// %p of packed and unpacked structs (also nested, in arrays, queues and
// associative arrays, and through $sformatf)
module t;
  typedef struct packed { logic [3:0] a; logic [7:0] b; } ps_t;
  typedef struct { ps_t p; int q; real r; string s; int arr[2]; } n_t;
  ps_t ps; n_t n; ps_t arr[2]; ps_t qq[$]; n_t m[string];
  string s;
  initial begin
    ps = '{a:4'hA, b:8'h5C};
    n.p = ps; n.q = -3; n.r = 1.5; n.s = "hi"; n.arr = '{7, 8};
    arr[0] = ps; arr[1] = '{1, 2};
    qq.push_back(ps); qq.push_back('{3,4});
    m["k"] = n;
    $display("%p", ps);
    $display("%h", ps);
    $display("%p", n);
    $display("%p", arr);
    $display("%p", qq);
    $display("%p", m);
    s = $sformatf("%p|%0d", n, n.q);
    $display("%s", s);
    $display("%p %p", n.p, arr[1]);
  end
endmodule
