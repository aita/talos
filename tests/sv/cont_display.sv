module top;
  int q[$];
  int d[];
  int a[string];
  string s[$];
  int qq[$][$];
  int m[int][$];
  int f[3] = '{1, 2, 3};
  int got[$];
  function automatic int sumq(int z[$]);
    int t = 0;
    foreach (z[i]) t += z[i];
    z.push_back(1000); // local copy only
    return t;
  endfunction
  typedef int iq_t[$];
  function automatic iq_t mkq(int n);
    iq_t r;
    for (int i = 0; i < n; i++) r.push_back(i * 10);
    return r;
  endfunction
  task automatic addq(input int z[$], output int o[$]);
    o = z;
    o.push_back(99);
  endtask
  initial begin
    q = '{1, -2, 3};
    d = new[2];
    a["x"] = 5; a["w"] = 6;
    s = '{"ab", "cd"};
    $display("%p", q);
    $display("%p", d);
    $display("%p", a);
    $display("%p", s);
    $display("%p", f);
    qq.push_back('{1, 2});
    qq.push_back('{3});
    qq[0].push_back(9);
    $display("qq size=%0d %0d %0d q00=%0d q02=%0d q10=%0d", qq.size(), qq[0].size(), qq[1].size(), qq[0][0], qq[0][2], qq[1][0]);
    $display("%p", qq);
    m[5].push_back(1);
    m[5].push_back(2);
    m[7] = '{3, 4, 5};
    $display("m5 size=%0d m7 size=%0d m7[2]=%0d", m[5].size(), m[7].size(), m[7][2]);
    $display("sum=%0d q size=%0d", sumq(q), q.size());
    got = mkq(4);
    $display("%p", got);
    addq(q, got);
    $display("%p", got);
    $display("mkq size=%0d", mkq(3).size());
  end
endmodule
