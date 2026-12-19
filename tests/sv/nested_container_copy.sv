// Arrays have value semantics (IEEE 1800-2017 7.6, 7.9.9, 7.10): copying a
// queue of queues, an associative array of queues or a dynamic array of
// dynamic arrays copies the nested arrays as well.
module t;
  typedef int q_t[$];
  int qq[$][$];
  int cp[$][$];
  int am[string][$];
  int am2[string][$];
  int da[][];
  int db[][];
  initial begin
    qq = '{'{1,2}, '{3}};
    cp = qq;
    cp[0][0] = 10;
    cp[1].push_back(4);
    $display("%0d %0d %0d | %0d %0d %0d", qq[0][0], qq[1].size(), qq.size(), cp[0][0], cp[1].size(), cp.size());
    am["a"] = '{5,6};
    am2 = am;
    am2["a"][1] = 60;
    am2["b"].push_back(7);
    $display("%0d %0d | %0d %0d %0d", am["a"][1], am.num(), am2["a"][1], am2.num(), am2["b"][0]);
    da = new[2];
    da[0] = new[3];
    da[1] = '{8, 9};
    db = da;
    db[1][0] = 80;
    db[0] = new[1];
    $display("%0d %0d | %0d %0d", da[1][0], da[0].size(), db[1][0], db[0].size());
    db = new[3](da);
    db[1][1] = 90;
    $display("%0d %0d %0d", da[1][1], db[1][1], db.size());
    qq.delete();
    $display("%0d %0d", qq.size(), cp[0].size());
  end
endmodule
