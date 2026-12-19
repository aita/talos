// let declarations (IEEE 1800-2017 11.12): untyped and typed formals,
// defaults, named arguments, package lets, lets in functions and blocks
package p;
  localparam int K = 3;
  function automatic int twice(int v); return 2 * v; endfunction
  let scale(x) = x * K;
  let dbl(x) = twice(x) + K;
endpackage

module top;
  import p::*;
  logic [3:0] a = 4'd12, b = 4'd15;
  logic [7:0] w;
  int i;
  let sum(x, y) = x + y;
  let sum8(logic [7:0] x, logic [7:0] y = 8'd1) = x + y;
  let max(m, n) = (m > n) ? m : n;
  let nopar = a & b;
  let in_range(v, lo = 0, hi = 10) = v >= lo && v <= hi;

  function automatic int f(int q);
    let inc(z) = z + 1;
    return inc(q) * 2;
  endfunction

  initial begin
    w = sum(a, b);           // context-determined: 8 bits
    $display("sum=%0d", w);
    $display("sum4=%0d", sum(a, b));
    $display("sum8=%0d", sum8(a, b));
    $display("sum8d=%0d", sum8(.x(a)));
    $display("max=%0d", max(a, b));
    $display("nopar=%0d", nopar);
    $display("range=%0d %0d %0d", in_range(5), in_range(11), in_range(11, .hi(20)));
    $display("scale=%0d %0d", scale(4), p::scale(5));
    $display("dbl=%0d", dbl(4));
    $display("f=%0d", f(6));
    begin : blk
      let sq(x) = x * x;
      i = 7;
      $display("sq=%0d", sq(i));
    end
  end
endmodule
