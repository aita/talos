module t; logic [99:0] a, b; logic [127:0] p;
initial begin a = 100'h1; a = a << 99; b = a >> 98; $display("%h %h", a, b); p = 64'hFFFF_FFFF_FFFF_FFFF * 64'hFFFF_FFFF_FFFF_FFFF; $display("%h", p);
 a = {50{2'b10}}; $display("%h", a); $display("%0d", 128'd340282366920938463463374607431768211455); end endmodule
