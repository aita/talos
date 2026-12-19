// DPI-C argument and result types: input / output / inout and results
module top;
  typedef struct packed { byte x; shortint y; bit [6:0] z; } s_t;
  typedef enum int { RED, GREEN, BLUE } color_t;

  import "DPI-C" function byte t_byte(input byte a, output byte o, inout byte io);
  import "DPI-C" function byte unsigned t_ubyte(input byte unsigned a);
  import "DPI-C" function shortint t_short(input shortint a, output shortint o, inout shortint io);
  import "DPI-C" function int t_int(input int a, output int o, inout int io);
  import "DPI-C" function int unsigned t_uint(input int unsigned a);
  import "DPI-C" function longint t_long(input longint a, output longint o, inout longint io);
  import "DPI-C" function real t_real(input real a, output real o, inout real io);
  import "DPI-C" function shortreal t_sreal(input shortreal a, output shortreal o, inout shortreal io);
  import "DPI-C" function bit t_bit(input bit a, output bit o, inout bit io);
  import "DPI-C" function logic t_logic(input logic a, output logic o, inout logic io);
  import "DPI-C" function string t_string(input string a, output string o, inout string io);
  import "DPI-C" function chandle t_new(input int n);
  import "DPI-C" function int t_deref(input chandle p, output chandle o);
  import "DPI-C" function void t_free(input chandle p);
  import "DPI-C" function void t_bitvec(input bit [69:0] a, output bit [69:0] o, inout bit [69:0] io);
  import "DPI-C" function bit [15:0] t_bitvec_ret(input bit [15:0] a);
  import "DPI-C" function void t_logicvec(input logic [39:0] a, output logic [39:0] o, inout logic [39:0] io);
  import "DPI-C" function int t_integer(input integer a, output integer o);
  import "DPI-C" function void t_struct(input s_t a, output s_t o);
  import "DPI-C" function color_t t_enum(input color_t e);
  import "DPI-C" function void t_void();

  byte b1, b2; shortint s1, s2; int i1, i2; longint l1, l2;
  real r1, r2; shortreal f1, f2; bit x1, x2; logic g1, g2;
  string str1, str2; chandle h, h2;
  bit [69:0] bv1, bv2; logic [39:0] lv1, lv2; integer n1; s_t st; color_t c;

  int r;
  initial begin
    b2 = 8'sd21;
    b1 = t_byte(-8'sd128, b1, b2);
    $display("byte: %0d %0d", b1, b2);
    $display("ubyte: %0d", t_ubyte(8'd100));
    s2 = -16'sd5;
    r = t_short(16'sd12345, s1, s2);
    $display("shortint: %0d %0d %0d", r, s1, s2);
    i2 = 1000;
    r = t_int(-123456, i1, i2);
    $display("int: %0d %0d %0d", r, i1, i2);
    $display("int unsigned: %0d", t_uint(32'd5));
    l2 = 64'sh0123456789abcdef;
    l2 = t_long(64'sd1000000007, l1, l2);
    $display("longint: %0d %0d", l1, l2);
    r2 = 2.0;
    r2 = t_real(3.0, r1, r2) + r2;
    $display("real: %g %g", r1, r2);
`ifndef VERILATOR
    // (Verilator 5.020 passes shortreal as a C double)
    f2 = 0.75;
    r1 = t_sreal(2.5, f1, f2);
    $display("shortreal: %g %g %g", r1, f1, f2);
`endif
    x2 = 0;
    x1 = t_bit(1, x1, x2);
    $display("bit: %b %b", x1, x2);
`ifndef VERILATOR
    g2 = 1'bx;
    g1 = t_logic(1'b1, g1, g2);
    $display("logic: %b %b", g1, g2);
    r = t_logic(1'bz, g1, g2);
    $display("logic: %0d %b", r, g1);
    g1 = t_logic(1'bx, g1, g2);
    $display("logic: %b", g1);
`endif
    str2 = "abc";
    str1 = t_string("hi", str1, str2);
    $display("string: %s %s", str1, str2);
    t_string("x", str1, str2);
    $display("string: %s %s", str1, str2);
    h = t_new(77);
    r = t_deref(h, h2);
    $display("chandle: %0d %0d", r, t_deref(h2, h));
    t_free(h);
    h = null;
    $display("chandle null: %0d", h == null);
    bv2 = 70'h3f_ffff_ffff_ffff_ffff;
    t_bitvec(70'h2a_1234_5678_9abc_def0, bv1, bv2);
    $display("bit vector: %h %h", bv1, bv2);
    $display("bit vector result: %h", t_bitvec_ret(16'h1234));
`ifndef VERILATOR
    lv2 = 40'h00_0000_0000;
    t_logicvec(40'b1010_xxzz_0101_zzxx_1111_0000_1x1z_0z0x_1100_0011, lv1, lv2);
    $display("logic vector: %b", lv1);
    $display("logic vector inout: %b", lv2);
    r = t_integer(32'bx, n1);
    $display("integer x: %0d %0d", r, n1);
`endif
    r = t_integer(41, n1);
    $display("integer: %0d %0d", r, n1);
    t_struct('{x: 8'h11, y: 16'h2233, z: 7'h44}, st);
    $display("struct: %h %h %h", st.x, st.y, st.z);
    c = t_enum(RED);
    $display("enum: %s", c.name());
    c = t_enum(BLUE);
    $display("enum: %s", c.name());
    t_void();
    $finish;
  end
endmodule
