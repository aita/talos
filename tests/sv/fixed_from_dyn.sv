// a queue / dynamic array stored into a fixed-size unpacked array (an
// output argument): element-wise when the lengths agree, a run-time error
// otherwise (IEEE 1800-2017 7.6)
module top;
  int a[4];
  function automatic void f(output int o[$], input int n);
    o = {};
    for (int i = 0; i < n; i++) o.push_back(i + 1);
  endfunction
  function automatic int g(output int o[], input int n);
    o = new[n];
    foreach (o[i]) o[i] = 10 + i;
    return n;
  endfunction
  task automatic t(output int o[$]);
    o = '{7, 8, 9, 10};
  endtask
  initial begin
    int r;
    f(a, 4);
    $display("%p", a);
    r = g(a, 4);
    $display("%p", a);
    t(a);
    $display("%p", a);
    f(a, 2);
    $display("%p", a);
  end
endmodule
