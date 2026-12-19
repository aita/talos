module t; int i; integer j; byte b; shortint sh; longint l; bit [3:0] bt;
initial begin $display("%0d %0d", i, j === 32'bx); b=200; $display("%0d", b); sh=-1; $display("%0d %h", sh, sh);
 l=64'h7FFF_FFFF_FFFF_FFFF; $display("%0d", l); bt=4'b1x0z; $display("%b", bt); i=4'bxx11; $display("%0d", i); end endmodule
