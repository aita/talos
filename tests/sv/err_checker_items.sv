// what a checker cannot contain (IEEE 1800-2017 17.2, 17.5)
module m; endmodule
checker c1(event e); m u(); endchecker
checker c2(event e); int k; always @e k <= 1; endchecker
checker c3(event e); int k; always_ff @e k = 1; endchecker
checker c4(event e); wire k; endchecker
checker c5(event e); rand bit r; a: assume property (@e r); endchecker
checker c6(input bit a); always_comb a = 1; endchecker
checker c7(input bit a); bit a; endchecker
checker c8(input bit a); c8 u(a); endchecker
module t;
  bit k;
  c1 u1(posedge k);
  c2 u2(posedge k);
  c3 u3(posedge k);
  c4 u4(posedge k);
  c5 u5(posedge k);
  c6 u6(k);
  c7 u7(k);
  c8 u8(k);
endmodule
