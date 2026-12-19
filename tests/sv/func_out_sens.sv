// output arguments of a function called in an expression: the formal is
// written by the call, not read by the caller, so @* / always_comb are not
// sensitive to it (another call of the function must not wake them)
module top;
  int a, y, o, z, p, idx;
  int arr[4];
  int other, o2;
  function int f(input int x, output int q);
    q = x + 1;
    return x * 2;
  endfunction
  always @* begin
    y = f(a, o);
    $display("%0t: @* a=%0d y=%0d", $time, a, y);
  end
  always_comb begin
    z = f(a + 100, arr[idx]);
  end
  always @(z) $display("%0t: z=%0d", $time, z);
  always @(arr[0] or arr[1]) $display("%0t: arr %0d %0d", $time, arr[0], arr[1]);
  initial begin
    #1 a = 3;
    #1 $display("%0t: o=%0d", $time, o);
    #1 other = f(10, o2);
    #1 other = f(20, o2);
    #1 idx = 1;
    #1 $display("%0t: other=%0d o2=%0d", $time, other, o2);
    $finish;
  end
endmodule
