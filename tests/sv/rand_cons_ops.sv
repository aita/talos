// operators in constraints: ?:, concatenation, unary and reduction
// operators, signed / and %, **, ~^, shifts, <->, $onehot / $onehot0 /
// $countones, array reduction methods; every solution is checked
module top;
  class C;
    rand bit [7:0] a, b, c;
    rand bit signed [7:0] s, t;
    rand bit [3:0] h, l;
    rand bit p, q;
    rand bit [3:0] arr [4];
    constraint c_cond { c == (p ? a : b); }
    constraint c_cat { {h, l} == a; }
    constraint c_un { (-a) != 8'd0; (~b) != 8'd0; &h == 0; |l == 1; ^a == p; ~|b == 0; ~&c == 1; ~^h == q; }
    constraint c_sdiv { t != 0; t > -5; t < 5; s / t == -2; s % t == -1 || s % t == 0 || s % t == 1; }
    constraint c_pow { b < 4; a ** 0 == 1; (b + 1) ** 2 < 17; }
    constraint c_xnor { (h ~^ l) != 4'hf; }
    constraint c_shift { (l << 1) < 16; (a >> 6) == 2'b10; (s >>> 7) == -1 || s >= 0; }
    constraint c_equiv { (p <-> q) == (h[0] == l[0]); }
    constraint c_onehot { $onehot(arr[0]); $onehot0(arr[1]); $countones(arr[2]) == 2; }
    constraint c_red { arr.sum() with (int'(item)) == 20; arr.product() with (int'(item)) != 0;
                       arr.and() == 0; arr.or() != 4'hf; arr.xor() == arr[3] ^ arr[0] ^ arr[1] ^ arr[2]; }
  endclass

  function automatic int bad(C x);
    int e = 0;
    if (x.c != (x.p ? x.a : x.b)) e |= 1;
    if ({x.h, x.l} != x.a) e |= 2;
    if (-x.a == 0 || ~x.b == 0 || &x.h || !(|x.l) || (^x.a) != x.p || ~|x.b || !(~&x.c) || (~^x.h) != x.q) e |= 4;
    if (x.t == 0 || x.s / x.t != -2 || x.t <= -5 || x.t >= 5) e |= 8;
    if (x.b >= 4 || (x.b + 1) ** 2 >= 17) e |= 16;
    if ((x.h ~^ x.l) == 4'hf) e |= 32;
    if ((x.a >> 6) != 2'b10 || (x.s < 0 && (x.s >>> 7) != -1)) e |= 64;
    if ((x.p == x.q) != (x.h[0] == x.l[0])) e |= 128;
    if (!$onehot(x.arr[0]) || !$onehot0(x.arr[1]) || $countones(x.arr[2]) != 2) e |= 256;
    if (x.arr[0] + x.arr[1] + x.arr[2] + x.arr[3] != 20 || (x.arr[0] & x.arr[1] & x.arr[2] & x.arr[3]) != 0
        || (x.arr[0] | x.arr[1] | x.arr[2] | x.arr[3]) == 4'hf
        || x.arr[0] * x.arr[1] * x.arr[2] * x.arr[3] == 0) e |= 512;
    return e;
  endfunction

  initial begin
    C x = new;
    int fails = 0, errs = 0, ps = 0;
    for (int i = 0; i < 40; i++) begin
      if (!x.randomize()) fails++;
      else begin
        errs |= bad(x);
        ps += x.p;
      end
    end
    $display("failed randomize: %0d, violated: %b, p varies: %0d", fails, errs[9:0], ps > 0 && ps < 40);
  end
endmodule
