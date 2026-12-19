// user-defined nettypes with and without a resolution function (IEEE 1800-2017 6.6.7)
module top;
  function automatic real real_sum(input real driver[]);
    real_sum = 0.0;
    foreach (driver[i]) real_sum += driver[i];
  endfunction
  nettype real rsum with real_sum;
  nettype real rplain;
  typedef struct packed { logic [3:0] a; logic [3:0] b; } pair_t;
  function automatic pair_t pmax(input pair_t d[]);
    pmax = '0;
    foreach (d[i]) begin
      if (d[i].a > pmax.a) pmax.a = d[i].a;
      if (d[i].b > pmax.b) pmax.b = d[i].b;
    end
  endfunction
  nettype pair_t pnet with pmax;
  rsum n;
  rplain q;
  pnet p;
  real x = 1.5, y = 2.25;
  pair_t u = 8'h31, w = 8'h17;
  assign n = x;
  assign n = y;
  assign q = x * 2;
  assign p = u;
  assign p = w;
  initial begin
    #1 $display("n=%0.2f q=%0.2f p=%h", n, q, p);
    x = 4.0;
    #1 $display("n=%0.2f q=%0.2f p=%h", n, q, p);
    w = 8'h5f;
    #1 $display("n=%0.2f p=%h", n, p);
  end
endmodule
