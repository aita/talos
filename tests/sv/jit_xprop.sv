// x / z handling of compiled code: wildcard equality, ?: with an unknown
// condition, $isunknown / $onehot / $onehot0 / $countones (x and z bits
// are not ones: IEEE 1800-2017 20.9), ** with negative and unknown
// operands, writes and reads with an unknown index
module top;
  reg [7:0] a, b;
  reg c;
  reg [7:0] m [0:3];
  reg [7:0] y1, y3, y4;
  reg y2, w1, w2, w3, u1, o1, o2;
  reg [3:0] n1;
  integer p1, p2, p3, p4, e;
  reg [1:0] idx;
  always @(a or b or c or e or idx) begin
    w1 = a ==? b;
    w2 = a !=? b;
    w3 = a ==? 8'b1x0z_????;
    y1 = c ? a : b;
    y2 = c ? a[0] : b[0];
    u1 = $isunknown(a);
    o1 = $onehot(a);
    o2 = $onehot0(a);
    n1 = $countones(a);
    p1 = (-1) ** e;
    p2 = 2 ** e;
    p3 = (-2) ** e;
    p4 = 0 ** e;
    m[idx] = a;
    y3 = m[idx];
    y4 = m[1];
  end
  task show;
    $display("a=%b b=%b c=%b: %b %b %b | %b %b | %b %b %b %0d | e=%0d %0d %0d %0d %0d | %b %b",
             a, b, c, w1, w2, w3, y1, y2, u1, o1, o2, n1, e, p1, p2, p3, p4, y3, y4);
  endtask
  initial begin
    m[0] = 0; m[1] = 1; m[2] = 2; m[3] = 3;
    #1 a = 8'b1000_0110; b = 8'b1000_0110; c = 1; e = 3; idx = 1;
    #1 show;
    b = 8'b1x0z_0110; c = 0; e = -1;
    #1 show;
    a = 8'b1001_1111; c = 1'bx; e = -2;
    #1 show;
    a = 8'b0010_0000; b = 8'b0010_x000; e = 0;
    #1 show;
    a = 8'b0000_0000; b = 8'b0000_0001; e = 'bx;
    #1 show;
    a = 8'b0100_000z;
    #1 show;
    a = 8'b0000_00x0; idx = 2'bx1;
    #1 show;
    idx = 1;
    #1 show;
  end
endmodule
