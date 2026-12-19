// whole unpacked-array blocking assignment with an intra-assignment delay:
// the right side is evaluated now, the array is assigned after the delay
module t;
  int a [3], b [3], c [2][2], d [2][2];
  event e;
  initial begin
    b = '{1, 2, 3};
    a = #5 b;
    b[0] = 99;                      // not visible in a: b was sampled at time 0
    $display("%0t a=%p", $time, a);
    d = '{'{1, 2}, '{3, 4}};
    c = #3 d;
    $display("%0t c=%0d %0d %0d %0d", $time, c[0][0], c[0][1], c[1][0], c[1][1]);
    b = '{7, 8, 9};
    fork
      begin #4 b[1] = 0; #1 -> e; end
    join_none
    a = @(e) b;
    $display("%0t a=%p", $time, a);
    b = '{1, 1, 1};
    a = repeat (2) @(e) b;
    $display("%0t a=%p", $time, a);
  end
  initial begin #20 -> e; #1 -> e; end
endmodule
