module top;
  int f[5] = '{3, 1, 4, 1, 5};
  int r[$];
  int d[];
  int g[3];
  initial begin
    $display("sum=%0d", f.sum());
    r = f.find with (item > 2);
    $display("%p", r);
    f.sort();
    $display("%p", f);
    f.reverse();
    $display("%p", f);
    r = f.unique();
    $display("%p size=%0d", r, f.size());
    d = '{7, 8, 9};
    g = d;
    $display("%p", g);
    r = '{1, 2, 3};
    g = r;
    $display("%p", g);
  end
endmodule
