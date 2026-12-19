// array methods (IEEE 1800-2017 7.12) on fixed-size arrays and containers
// whose elements are containers: locator and reduction methods with a with
// clause, reverse; located elements are copies
module top;
  int qa[3][$];
  int q2[2][2][$];
  int r[$];
  int qr[$][$];
  int ix[$];
  initial begin
    qa[0] = '{1,2}; qa[1] = '{5}; qa[2] = '{1,2};
    r = qa[0].find(x) with (x > 1);
    $display("%p", r);
    q2[1][1] = '{7,8};
    $display("%0d", q2[1][1].sum());
    $display("%0d", q2[0] == q2[1]);
    q2[0] = q2[1];
    $display("%0d %p", q2[0] == q2[1], q2);
    ix = qa.find_index(x) with (x.size() == 2);
    $display("%p", ix);
    qr = qa.find(x) with (x.sum() > 2);
    qr[0].push_back(9);
    $display("%p %p", qr, qa);
    qa[2].push_back(3);
    qa.reverse();
    $display("%p", qa);
    qr = qa.unique(x) with (x.size());
    $display("%p", qr);
    $display("%0d", qa.sum(x) with (x.size()));
  end
endmodule

module top2;
  int qq[$][$];
  string m[string][$];
  function automatic int cnt(int q[$][$]);
    int r[$][$];
    r = q.find(x) with (x.size() > 1 && x.index != 0);
    return r.size();
  endfunction
  initial begin
    int r[$][$];
    int k[$];
    qq = '{'{1}, '{2, 3}, '{4, 5, 6}};
    r = qq.find_last(x) with (x.size() > 1);
    r[0][0] = 99;
    $display("%p %p", r, qq);
    r = qq.max(x) with (x.sum());
    $display("%p %0d", r, cnt(qq));
    m["a"] = '{"x"}; m["b"] = '{"y", "z"};
    k = qq.find_index with (item[0] > 1);
    $display("%p", k);
    $display("%p", m.find_index(x) with (x.size() == 2));
    $display("%0d", qq.sum() with (item.size()));
  end
endmodule
