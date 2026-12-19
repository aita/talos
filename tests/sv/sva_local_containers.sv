// Local variables (IEEE 1800-2017 16.10) of unpacked array, queue, dynamic
// array, associative array and string types, as declared variables and as
// local formal arguments (16.8.2). Containers have value semantics: every
// thread has its own copy, and the two branches of an `or` change their
// copies independently. A method of a local container (`q.push_back(x)`)
// in a match item changes the thread's copy at once.
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int i = 0;
  always @(negedge clk) i <= i + 1;
  // value at clock tick k (time 10k+5): i == k

  property p_q;
    int q[$] = {};
    @(posedge clk) (i == 1, q.push_back(i)) ##1 ((1, q.push_back(100)) or (1, q.push_back(200), q.push_back(i)))
      ##1 (1, $display("%0t q=%0d,%0d,%0d n=%0d", $time, q[0], q[1], q[2], q.size()));
  endproperty
  c_q: cover property (p_q);

  // overlapping attempts have their own copies
  property p_dyn;
    int d[];
    @(posedge clk) (i inside {1, 2}, d = new[i]) ##1 (1, d[0] = i * 10) ##1 (d.size() <= 2, $display("%0t d size=%0d d0=%0d", $time, d.size(), d[0]));
  endproperty
  c_dyn: cover property (p_dyn);

  property p_m;
    int m[string];
    @(posedge clk) (i == 1, m["a"] = i) ##1 (1, m["b"] = i * 10) ##1 (m.num() == 2, $display("%0t m a=%0d b=%0d ex=%0d", $time, m["a"], m["b"], m.exists("c")));
  endproperty
  c_m: cover property (p_m);

  property p_a;
    int a[3];
    @(posedge clk) (i == 1, a[0] = i, a[1] = 2 * i) ##1 (1, a[2] = a[0] + a[1]) ##1 (a[2] == 3, $display("%0t a=%0d %0d %0d", $time, a[0], a[1], a[2]));
  endproperty
  c_a: cover property (p_a);

  // queues of queues, queues of strings, associative arrays with a default
  property p_nest;
    int nq[$][$];
    string sq[$];
    int ad[int];
    @(posedge clk) (i == 1, nq = '{'{1, 2}, '{3}}, sq = {"ab", "c"}, ad = '{default: 9}) ##1
      (1, nq[1].push_back(i), sq[0] = {sq[0], "x"}, ad[5] = i) ##1
      (nq[1].size() == 2, $display("%0t nest: %0d %0d %s %s %0d %0d", $time, nq[0][1], nq[1][1], sq[0], sq[1], ad[5], ad[6]));
  endproperty
  c_nest: cover property (p_nest);

  // local formal arguments of array and queue types
  typedef int arr3_t[3];
  typedef int q_t[$];
  sequence s_arr(local input arr3_t a, local output int sum);
    (1, a[1] += 10) ##1 (1, sum = a[0] + a[1] + a[2]);
  endsequence
  property p_f;
    int r;
    arr3_t b;
    @(posedge clk) (i == 1, b = '{1, 2, 3}) ##1 s_arr(b, r) ##0 (1, $display("%0t formal: r=%0d b1=%0d", $time, r, b[1]));
  endproperty
  c_f: cover property (p_f);
  sequence s_q(local inout q_t q);
    (1, q.push_front(i)) ##1 (1, q.push_back(-1));
  endsequence
  property p_qf;
    q_t qq = {};
    @(posedge clk) (i == 1, qq = {7}) ##0 s_q(qq) ##1 (1, $display("%0t inout q: %0d %0d %0d n=%0d", $time, qq[0], qq[1], qq[2], qq.size()));
  endproperty
  c_qf: cover property (p_qf);

  initial #60 $finish;
endmodule
