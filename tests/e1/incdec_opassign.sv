module t; integer a=5; logic [3:0] m=4'hF;
initial begin a++; a+=10; a-=3; a*=2; a/=3; $display("%0d", a); a<<=2; $display("%0d", a); m++; $display("%0d", m);
 a &= 6; a |= 1; a ^= 3; $display("%0d", a); end endmodule
