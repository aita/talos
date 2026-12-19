module top;
  real rq[$];
  int q[$];
  byte bq[$];
  int unsigned u[];
  int m[string];
  int cnt;
  initial begin
    rq = '{1.5, 2.25};
    rq.push_back(3.0);
    $display("rsum=%f n=%0d", rq.sum(), $size(rq));
    $display("rmax=%p all=%p", rq.max(), rq);
    q = '{5, 6, 7, 8};
    q = q[1:$];
    $display("%p", q);
    for (int i = 0; i < q.size(); i++) cnt += q[i];
    $display("cnt=%0d", cnt);
    bq = '{-1, 2, -3};
    $display("bsum=%0d", bq.sum());
    $display("bsum32=%0d", bq.sum() with (int'(item)));
    u = new[3];
    u[0] = 32'hffffffff;
    $display("u0=%0d", u[0]);
    m["a"] = 1; m["b"] = 2;
    foreach (m[k]) m[k] = m[k] * 10;
    $display("%p", m);
    q.delete();
    $display("q empty: %p size=%0d", q, q.size());
  end
endmodule
