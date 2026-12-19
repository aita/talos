module dev(inout wire [7:0] bus, input en, input [7:0] d, output [7:0] seen);
  assign bus = en ? d : 8'bz;
  assign seen = bus;
endmodule
module od(inout wire line, input pull_low);
  assign line = pull_low ? 1'b0 : 1'bz;
endmodule
module t;
  wire [7:0] bus;
  reg e1, e2, e3;
  reg [7:0] v1, v2, v3;
  wire [7:0] s1, s2;
  dev u1(.bus(bus), .en(e1), .d(v1), .seen(s1));
  dev u2(.bus(bus), .en(e2), .d(v2), .seen(s2));
  assign bus = e3 ? v3 : 8'hzz;
  wire sda;
  reg l1, l2;
  pullup (sda);
  od o1(sda, l1);
  od o2(.line(sda), .pull_low(l2));
  initial begin
    $monitor("%0t bus=%h s1=%h s2=%h sda=%b", $time, bus, s1, s2, sda);
    e1 = 0; e2 = 0; e3 = 0; v1 = 8'h11; v2 = 8'h22; v3 = 8'h33; l1 = 0; l2 = 0;
    #1 e1 = 1;
    #1 e1 = 0; e2 = 1;
    #1 e3 = 1;
    #1 e2 = 0; v3 = 8'h0f;
    #1 e3 = 0; l1 = 1;
    #1 l2 = 1;
    #1 l1 = 0;
    #1 l2 = 0;
    #1 $finish;
  end
endmodule
