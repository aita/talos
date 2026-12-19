// unpacked array arguments of DPI imports
module top;
  import "DPI-C" function int a_sum4(input int a[4]);
  import "DPI-C" function void a_fill4(output int a[4]);
  import "DPI-C" function void a_rev_bytes(inout byte a[0:4]);
  import "DPI-C" function real a_rsum(input real a[3]);
  import "DPI-C" function int o_sum(input int a[]);
  import "DPI-C" function void o_info(input int a[]);
  import "DPI-C" function int o_first(input int a[]);
  import "DPI-C" function void o_scale(inout int a[], input int k);
  import "DPI-C" function void o_square(input int a[], output int b[]);
  import "DPI-C" function void o_bitvec(inout bit [11:0] a[]);
  import "DPI-C" function void o_logicvec(inout logic [3:0] a[]);
  import "DPI-C" function int o_bits(inout bit a[]);
  import "DPI-C" function void o_logics(inout logic a[]);
  import "DPI-C" function real o_rsum(input real a[]);
  import "DPI-C" function void o_strings(input string a[]);

  int a4[4] = '{1, 2, 3, 4};
  int b4[4];
  byte by[0:4] = '{1, 2, 3, 4, 5};
  real ra[3] = '{0.5, 1.25, 2.0};
  int d[];
  int sq[6];
  int d6[6];
  int r5[7:3];
  bit [11:0] bv[3] = '{12'h001, 12'hffe, 12'h123};
  logic [3:0] lv[2] = '{4'b1010, 4'b0011};
  bit bb[5] = '{1, 0, 1, 1, 0};
  logic ll[4] = '{0, 1, 0, 1};
  string ss[3] = '{"one", "two", "three"};
  int r;

  initial begin
    $display("sum4: %0d", a_sum4(a4));
    a_fill4(b4);
    $display("fill4: %0d %0d %0d %0d", b4[0], b4[1], b4[2], b4[3]);
    a_rev_bytes(by);
    $display("rev: %0d %0d %0d %0d %0d", by[0], by[1], by[2], by[3], by[4]);
    $display("rsum: %g", a_rsum(ra));
    $display("open sum: %0d", o_sum(a4));
    o_info(a4);
    foreach (d6[i]) d6[i] = i + 1;
    o_info(d6);
    foreach (r5[i]) r5[i] = i * 10;
    o_info(r5);
    $display("open sum [7:3]: %0d %0d", o_sum(r5), o_first(r5));
    o_scale(d6, 3);
    $display("scaled: %0d %0d %0d %0d %0d %0d", d6[0], d6[1], d6[2], d6[3], d6[4], d6[5]);
    o_square(d6, sq);
    $display("squares: %0d %0d %0d %0d %0d %0d", sq[0], sq[1], sq[2], sq[3], sq[4], sq[5]);
`ifndef VERILATOR
    // dynamic arrays as open array actuals
    d = new[5];
    foreach (d[i]) d[i] = i + 1;
    o_info(d);
    $display("open sum dyn: %0d", o_sum(d));
    o_scale(d, -1);
    $display("scaled dyn: %p", d);
`endif
    o_bitvec(bv);
    $display("bitvec: %h %h %h", bv[0], bv[1], bv[2]);
`ifndef VERILATOR
    o_logicvec(lv);
    $display("logicvec: %b %b", lv[0], lv[1]);
`endif
    r = o_bits(bb);
    $display("bits: %0d %b%b%b%b%b", r, bb[0], bb[1], bb[2], bb[3], bb[4]);
`ifndef VERILATOR
    o_logics(ll);
    $display("logics: %b%b%b%b", ll[0], ll[1], ll[2], ll[3]);
`endif
    $display("real open: %g", o_rsum(ra));
`ifndef VERILATOR
    // Verilator passes string open-array elements as std::string, not const char*
    o_strings(ss);
`endif
    $finish;
  end
endmodule
