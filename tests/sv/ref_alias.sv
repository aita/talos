// Arguments passed by reference alias their actuals while the call runs:
// writes are visible at once, in both directions (IEEE 1800-2017 13.5.2)
module top;
  int v, w, arr[4], wakeups;
  int q[$];

  task automatic slow_set(ref int x);
    x = 1;
    #10 x = 2;
    #10 x++;
  endtask

  task automatic watch(const ref int x, output int s1, output int s2);
    s1 = x;
    #10 s2 = x;
  endtask

  task automatic two(ref int a, ref int b);
    a = 5;
    $display("two: b=%0d", b);
    b = b + 1;
    $display("two: a=%0d", a);
  endtask

  task automatic pass_on(ref int y);
    two(y, w);
    slow_set(y);
  endtask

  task automatic rec(ref int c, input int n);
    if (n == 0) return;
    c = c + 1;
    rec(c, n - 1);
  endtask

  // the actual is a local of the caller, a recursive call of the same task
  task automatic nest(ref int x, input int n);
    int loc;
    loc = n;
    if (n > 0) begin
      nest(loc, n - 1);
      x = x + loc;
    end
  endtask

  function automatic int bump(ref int x, const ref int y);
    x = x + 10;
    return y;
  endfunction

  task automatic push(ref int qq[$], input int n);
    qq.push_back(n);
    qq = {qq, n + 1};
  endtask

  always @(v) wakeups++;

  initial begin
    int a, b;
    v = 0;
    #1;
    fork
      slow_set(v);
      begin
        #5 $display("t=5 v=%0d", v);
        #10 $display("t=15 v=%0d", v);
      end
    join
    #1 $display("v=%0d wakeups=%0d", v, wakeups);
    fork
      watch(v, a, b);
      #5 v = 8;
    join
    $display("watch %0d %0d", a, b);
    w = 0;
    two(w, w);
    $display("w=%0d", w);
    arr = '{1, 2, 3, 4};
    two(arr[1], arr[2]);
    $display("arr=%p", arr);
    pass_on(arr[3]);
    $display("arr=%p w=%0d", arr, w);
    v = 0;
    rec(v, 4);
    $display("rec v=%0d", v);
    v = 100;
    nest(v, 3);
    $display("nest v=%0d", v);
    v = 1;
    $display("bump %0d v=%0d", bump(v, v), v);
    push(q, 3);
    $display("q=%p", q);
  end
endmodule
