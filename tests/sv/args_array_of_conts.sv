// unpacked arrays of queues as input, output and ref arguments (13.5) and
// equality of multi-dimensional arrays of containers (7.4.5)
module top;
  int qa[3][$];
  int qb[3][$];
  int da[2][];
  int ma[2][string];
  int q2[2][2][$];
  function automatic int total(int a[3][$]);
    int s = 0;
    foreach (a[i]) foreach (a[i][j]) s += a[i][j];
    a[0].push_back(100);
    return s;
  endfunction
  task automatic fill(output int a[3][$], input int n);
    foreach (a[i]) begin a[i].delete(); repeat (n) a[i].push_back(i); end
  endtask
  task automatic addone(ref int a[3][$]);
    foreach (a[i]) a[i].push_back(1);
  endtask
  initial begin
    qa[0] = '{1, 2}; qa[2] = '{3};
    $display("%0d %p", total(qa), qa);
    fill(qb, 2);
    $display("%p", qb);
    addone(qb);
    $display("%p", qb);
    $display("%0d %0d", qa == qb, qa != qb);
    qb = qa;
    $display("%0d", qa == qb);
    q2[1][0] = '{5};
    $display("%p %0d", q2, q2[1] == q2[0]);
    foreach (q2[i, j]) $display("%0d %0d %0d", i, j, q2[i][j].size());
  end
endmodule
