// reduction methods (sum, product, and, or, xor) of fixed-size unpacked
// arrays held in class properties, in procedural code and in constraints
// (18.5.8.2)
class A;
  rand int b[5];
  rand bit [3:0] c[2:0];
  rand bit [7:0] d[3];
  int fixed[4] = '{1, 2, 3, 4};
  constraint cb { b.sum() == 5; foreach (b[i]) b[i] inside {[0:3]}; }
  constraint cc { c.sum() == 4'd8; c.xor() == 4'd4; }
  constraint cd { d.and() == 8'h0f; d.or() == 8'hff; }
endclass
module t;
  A a = new;
  int ok = 1;
  bit [3:0] s4;
  initial begin
    $display("fixed: %0d %0d %0d %0d %0d", a.fixed.sum(), a.fixed.product(), a.fixed.and(), a.fixed.or(), a.fixed.xor());
    repeat (20) begin
      if (!a.randomize()) ok = 0;
      if (a.b[0] + a.b[1] + a.b[2] + a.b[3] + a.b[4] != 5) ok = 0;
      s4 = a.c[0] + a.c[1] + a.c[2];
      if (s4 != 8 || (a.c[0] ^ a.c[1] ^ a.c[2]) != 4) ok = 0;
      if ((a.d[0] & a.d[1] & a.d[2]) != 8'h0f || (a.d[0] | a.d[1] | a.d[2]) != 8'hff) ok = 0;
      if (a.b.sum() != 5 || a.c.sum() != 8) ok = 0;
    end
    $display("constraints ok: %0d", ok);
  end
endmodule
