module t;
  reg a, b;
  wire y;
  assign y = a;
  assign y = b;
  reg [3:0] p, q;
  wire [3:0] v;
  assign v = p;
  assign v = q;
  reg en1, en2;
  reg [7:0] d1, d2;
  wire [7:0] bus;
  assign bus = en1 ? d1 : 8'bz;
  assign bus = en2 ? d2 : 'bz;
  wire [3:0] part;
  assign part[1:0] = p[1:0];
  assign part[3:2] = q[3:2];
  wire undriven;
  initial begin
    $monitor("%0t y=%b v=%b bus=%h part=%b u=%b", $time, y, v, bus, part, undriven);
    a = 0; b = 1; p = 4'b0011; q = 4'b0101; en1 = 0; en2 = 0; d1 = 8'h5a; d2 = 8'ha5;
    #1 b = 0;
    #1 a = 1'bz; p = 4'bzzzz;
    #1 b = 1'bx; en1 = 1;
    #1 en2 = 1;
    #1 en1 = 0; a = 1; b = 1'bz;
    #1 d2 = 8'hzx;
    #1 en2 = 1'bx; en1 = 0; d2 = 8'hff;
    #1 $finish;
  end
endmodule
