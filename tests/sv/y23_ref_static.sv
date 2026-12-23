// ref static arguments (IEEE 1800-2023 13.5.2), and reference arguments
// written by the processes of a fork-join
module t;
  int v, a[3]; int q[$];
  task automatic other(ref int x); x += 100; endtask
  task automatic tk(ref static int r, ref static int s[$], input int d);
    automatic int k = d;
    fork begin #(k) r = r + k; s.push_back(k); other(r); end join_none
  endtask
  task automatic nest(ref static int r); tk(r, q, 1); endtask
  task automatic pj(ref int r);
    fork #1 r = 7; begin #2 $display("in %0d", r); r++; end join
  endtask
  task automatic outer; int loc = 1; pj(loc); $display("loc %0d", loc); endtask
  function automatic void ff(ref static int r); fork #1 r = 77; join_none endfunction
  task automatic rec(ref static int r, input int n);
    if (n > 0) rec(r, n - 1);
    fork begin #(n + 1) r = r * 10 + n; end join_none
  endtask
  initial begin
    tk(v, q, 2); tk(a[1], q, 3); nest(a[2]);
    #5 $display("%0d %p %p", v, a, q);
    outer; pj(a[0]); $display("%p", a);
    ff(v); #2 $display("%0d", v);
    v = 0; rec(v, 3); #6 $display("%0d", v);
  end
endmodule
