// Connections to arrays of instances (IEEE 1800-2017 23.3.3.5): a vector
// n times as wide as the port is split, the left index of the array range
// taking the most significant bits, whatever the directions of the array
// range and of the vector's range; a vector as wide as the port goes to
// every instance. Part-selects, concatenations and two-dimensional packed
// arrays are split as well.
module rot #(parameter W = 2) (input [W-1:0] a, output [W-1:0] y);
  assign y = {a[0], a[W-1:1]};
endmodule
module pick(input [7:0] a, input [1:0] s, output [1:0] y);
  assign y = a[s*2 +: 2];
endmodule
module top;
  reg [7:0] dn = 8'b11_10_01_00;
  reg [0:7] up = 8'b11_10_01_00;
  reg [8:1] off = 8'b10_11_00_01;
  reg [1:0][5:0] pk = {6'b100001, 6'b110000};
  wire [7:0] y1, y2, y5;
  wire [0:7] y3;
  wire [8:1] y4;
  wire [3:0] y6, y7;
  wire [1:0][5:0] y8;
  wire [11:0] y9;
  rot a[3:0] (.a(dn), .y(y1));
  rot b[0:3] (dn, y2);
  rot c[1:4] (up, y3);
  rot d[4:1] (.a(off), .y(y4));
  pick e[3:0] (.a(dn), .s(8'b00_01_10_11), .y(y5));
  rot f[1:2] (.a(off[8:5]), .y({y6[1:0], y7[3:2]}));
  assign y6[3:2] = 2'b10, y7[1:0] = 2'b01;
  rot #(6) g[0:1] (pk, y8);
  rot #(3) h[3:0] (.a({dn[3:0], up[0:3], 4'ha}), .y(y9));
  initial begin
    #1 $display("%b %b %b %b", y1, y2, y3, y4);
    $display("%b %b %b %b %b", y5, y6, y7, y8, y9);
  end
endmodule
