// Hierarchical references to the arguments and variables of static tasks
// and functions (IEEE 1800-2017 13.3.1): they keep the values of the last
// call, also for dynamic array and queue arguments passed by value
module test;
  function int sda(input int a[]);
    int n;
    n = a.size();
    a[0] = a[0] + 100;
    return n;
  endfunction
  function int sq(input int q[$]);
    q.push_back(7);
    return q.size();
  endfunction
  function int f(input int x);
    int y;
    y = x + 1;
    return y;
  endfunction
  task t(input [7:0] v, output [7:0] o);
    reg [7:0] tmp;
    tmp = v ^ 8'hff;
    o = tmp;
  endtask
  int a1[], q1[$];
  reg [7:0] r;
  initial begin
    a1 = new[2];
    a1[0] = 10;
    q1 = {1, 2};
    $display("%0d %0d %0d", sda(a1), sq(q1), f(3));
    $display("%0d %0d", a1[0], q1.size());
    $display("%0d %0d %0d %0d %0d", f.x, f.y, sda.a[0], sda.a.size(), sda.n);
    $display("%0d %0d", sq.q.size(), sq.q[2]);
    t(8'h0f, r);
    $display("%h %h %h", t.v, t.tmp, r);
  end
endmodule
