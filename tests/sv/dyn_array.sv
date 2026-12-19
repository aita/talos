module top;
  int d[];
  int e[];
  int f[4] = '{10, 20, 30, 40};
  logic [7:0] b[];
  int i;
  function automatic int total(int a[]);
    int s = 0;
    foreach (a[k]) s += a[k];
    return s;
  endfunction
  function automatic int dbl_last(ref int x);
    return 0;
  endfunction
  initial begin
    $display("size0=%0d", d.size());
    d = new[3];
    $display("size=%0d d0=%0d", d.size(), d[0]);
    d[0] = 5; d[1] = 6; d[2] = 7;
    d[5] = 9;   // out of range write ignored
    $display("d=%0d %0d %0d oor=%0d", d[0], d[1], d[2], d[7]);
    e = d;
    e[0] = 100;
    $display("copy: d0=%0d e0=%0d", d[0], e[0]);
    d = new[5](d);
    $display("resized size=%0d %0d %0d %0d %0d %0d", d.size(), d[0], d[1], d[2], d[3], d[4]);
    d = new[2](d);
    $display("shrunk size=%0d %0d %0d", d.size(), d[0], d[1]);
    d = '{1, 2, 3, 4};
    $display("pattern size=%0d sum=%0d", d.size(), total(d));
    d = f;
    $display("from fixed size=%0d %0d", $size(d), d[3]);
    foreach (d[k]) $display("d[%0d]=%0d", k, d[k]);
    d.delete();
    $display("deleted size=%0d", d.size());
    b = new[2];
    $display("b0=%b", b[0]);
    b[1] = 8'hA5;
    $display("b1=%h", b[1]);
    i = 0;
    d = new[4];
    foreach (d[k]) d[k] = k * k;
    $display("high=%0d low=%0d sum=%0d", $high(d), $low(d), d.sum());
  end
endmodule
