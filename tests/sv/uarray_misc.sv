// Unpacked-array ports (IEEE 1800-2017 23.3.3.6) with port defaults,
// string literals assigned to unpacked byte arrays (5.9), $bits and
// array queries of sub-arrays, slices and typedefs with unpacked
// dimensions (20.6.2, 20.7, out-of-range dimension: 'x), a member of a
// packed struct element selected by a variable index.
module src_m(output logic [7:0] op[1:0], input [3:0] in[0:2] = '{1, 2, 3});
  assign op[0] = 8'd1 + in[0];
  assign op[1] = 8'd2 + in[2];
endmodule

module pass_m(input [7:0] a[0:1], output [7:0] b[0:1]);
  assign b[0] = a[1];
  assign b[1] = a[0];
endmodule

module t;
  logic [7:0] v[1:0];
  reg [7:0] A[0:1];
  wire [7:0] B[0:1];
  logic [3:0] n[3];
  logic [7:0] w[1:0];

  src_m s1(v);
  src_m s2(.op(w), .in(n));
  pass_m p(.a(A), .b(B));

  byte desc[3:0] = "AB\n";
  byte asc[0:3];
  byte trunc[1:0];
  byte nest[0:1][2:0] = '{"abc", "cd"};
  assign asc = "XY";

  typedef bit T[3:0];
  typedef logic [3:0] U[2][5];
  T x;
  byte y[7:0][2:0];
  reg [7:0] values[0:1];
  integer i;

  typedef struct packed { logic [7:0] d; logic k; } w_t;
  w_t ws[4];
  logic [7:0] li;

  initial begin
    A[0] = 10;
    A[1] = 20;
    n = '{4'd5, 4'd6, 4'd7};
    #1;
    $display("%0d %0d %0d %0d", v[0], v[1], w[0], w[1]);
    $display("%0d %0d", B[0], B[1]);
    A[1] = 30;
    #1 $display("%0d %0d", B[0], B[1]);

    $display("%h %h %h %h", desc[3], desc[2], desc[1], desc[0]);
    $display("%h %h %h %h", asc[0], asc[1], asc[2], asc[3]);
    trunc = "ABC";
    $display("%h %h", trunc[1], trunc[0]);
    $display("%s%s%s %s%s%s", nest[0][2], nest[0][1], nest[0][0], nest[1][2], nest[1][1], nest[1][0]);

    i = 4;
    $display("%0d %0d %0d %0d %0d %0d", $bits(x), $bits(T), $bits(y), $bits(y[0]), $bits(y[1:0]), $bits(y[i-:2]));
    $display("%0d %0d %0d %0d", $size(U), $size(U, 2), $bits(U), $dimensions(U));
    $display("%0d %0d %0d", $left(y[3], 1), $size(y[2:0]), $unpacked_dimensions(y[1]));
    $display("%b %b %b", $left(values, 0), $size(values, 3), $increment(values, 2));

    for (li = 0; li < 4; li++)
      ws[li].d = li + 8'd10;
    for (li = 0; li < 4; li++)
      $display("%b %0d", ws[li].k, ws[li].d);
  end
endmodule
