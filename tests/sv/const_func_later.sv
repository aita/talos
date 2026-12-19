// A constant function may be called before its declaration
// (IEEE 1800-2017 13.4.3)
module sub #(parameter N = 10, parameter W = lg(N)) ();
  localparam D = twice(W);
  initial $display("N=%0d W=%0d D=%0d", N, W, D);
  function automatic integer lg(input integer v);
    integer r;
    r = 0;
    while ((1 << r) < v) r = r + 1;
    return r;
  endfunction
  function integer twice(input integer v);
    twice = 2 * v;
  endfunction
endmodule

module top;
  localparam a = fun(3);
  localparam [7:0] b = fun(a) + 1;
  sub #(.N(100)) s1 ();
  sub s2 ();
  initial $display("a=%0d b=%0d", a, b);
  function int fun(int val);
    return val + 1;
  endfunction
endmodule
