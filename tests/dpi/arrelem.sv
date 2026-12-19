// svdpi.h element accessors of 2- and 3-dimensional open arrays: single
// bits and logic values (svGet/PutBitArrElem2/3, svGet/PutLogicArrElem1/2/3)
// and vectors (svGet/Put{Bit,Logic}ArrElem{2,3}VecVal), with non-zero-based
// and descending index ranges
module top;
  import "DPI-C" function void bits2(inout bit a[][]);
  import "DPI-C" function void bits3(inout bit a[][][]);
  import "DPI-C" function void vec2(inout bit [11:0] a[][]);
  import "DPI-C" function void vec3(inout bit [7:0] a[][][]);
`ifndef VERILATOR
  import "DPI-C" function void logic1(inout logic a[]);
  import "DPI-C" function void logic2(inout logic a[][]);
  import "DPI-C" function void logic3(inout logic a[][][]);
  import "DPI-C" function void lvec2(inout logic [5:0] a[][]);
  import "DPI-C" function void lvec3(inout logic [3:0] a[][][]);
`endif

  bit b2[2][3];
  bit b3[1:2][0:1][3:2];
  bit [11:0] v2[2][2];
  bit [7:0] v3[2][1:0][2];
  logic l1[4];
  logic l2[2][2];
  logic l3[2][2][2];
  logic [5:0] lv2[1:0][2];
  logic [3:0] lv3[2][2][2];

  initial begin
    foreach (b2[i, j]) b2[i][j] = (i + j) % 2;
    bits2(b2);
    $display("b2: %b%b%b %b%b%b", b2[0][0], b2[0][1], b2[0][2], b2[1][0], b2[1][1], b2[1][2]);
    foreach (b3[i, j, k]) b3[i][j][k] = (i == 2 && k == 3);
    bits3(b3);
    foreach (b3[i, j, k]) $write("%b", b3[i][j][k]);
    $display("");
    foreach (v2[i, j]) v2[i][j] = 12'h100 * i + j;
    vec2(v2);
    $display("v2: %h %h %h %h", v2[0][0], v2[0][1], v2[1][0], v2[1][1]);
    foreach (v3[i, j, k]) v3[i][j][k] = 8'(i * 4 + j * 2 + k);
    vec3(v3);
    foreach (v3[i, j, k]) $write("%h ", v3[i][j][k]);
    $display("");
`ifndef VERILATOR
    l1 = '{1'b0, 1'b1, 1'bx, 1'bz};
    logic1(l1);
    $display("l1: %b%b%b%b", l1[0], l1[1], l1[2], l1[3]);
    l2 = '{'{1'b0, 1'bx}, '{1'bz, 1'b1}};
    logic2(l2);
    $display("l2: %b%b %b%b", l2[0][0], l2[0][1], l2[1][0], l2[1][1]);
    foreach (l3[i, j, k]) l3[i][j][k] = 1'b0;
    l3[1][0][1] = 1'bx;
    logic3(l3);
    foreach (l3[i, j, k]) $write("%b", l3[i][j][k]);
    $display("");
    foreach (lv2[i, j]) lv2[i][j] = 6'(i * 2 + j);
    lv2[0][1] = 6'b1x0z10;
    lvec2(lv2);
    $display("lv2: %b %b %b %b", lv2[1][0], lv2[1][1], lv2[0][0], lv2[0][1]);
    foreach (lv3[i, j, k]) lv3[i][j][k] = 4'(i * 4 + j * 2 + k);
    lv3[0][1][0] = 4'bxz10;
    lvec3(lv3);
    foreach (lv3[i, j, k]) $write("%b ", lv3[i][j][k]);
    $display("");
`endif
    $finish;
  end
endmodule
