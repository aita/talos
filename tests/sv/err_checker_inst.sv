// wrong checker instances (IEEE 1800-2017 17.3)
checker c(untyped a, event e); p: assert property (@e a); endchecker
checker d(input bit a, event e = $inferred_clock); endchecker
checker o(output bit a); assign a = 1; endchecker
module t;
  bit x, k;
  c u1(x);
  c u2(x, posedge k, x);
  c u3(.a(x), .z(k));
  c u4(.a(x), .a(x), .e(k));
  d u5(k);
  d u6(posedge k, posedge k);
  o u7(k + 1);
  initial begin
    automatic int q = 1;
    c u8(q, posedge k);
  end
endmodule
