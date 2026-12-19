module t;
  function automatic int fib(int n);
    if (n < 2) return n;
    return fib(n - 1) + fib(n - 2);
  endfunction
  task automatic swap(inout int a, inout int b);
    int t;
    t = a; a = b; b = t;
  endtask
  task automatic divmod(input int a, input int b, output int q, output int r);
    q = a / b;
    r = a % b;
  endtask
  int x, y, q, r, i;
  initial begin
    $display("%0d", fib(15));
    x = 3; y = 9;
    swap(x, y);
    $display("%0d %0d", x, y);
    divmod(47, 5, q, r);
    $display("%0d %0d", q, r);
    i = 0;
    do i += 3; while (i < 20);
    $display("%0d", i);
    x = 5; x <<= 2; x -= 1; x |= 64;
    $display("%0d", x);
  end
endmodule
