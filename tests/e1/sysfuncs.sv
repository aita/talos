module t; initial begin $display("%0d %0d %0d %0d", $clog2(1), $clog2(2), $clog2(17), $clog2(256));
 $display("%0d %b %b %b", $countones(8'b1011_0110), $onehot(4'b0100), $onehot0(4'b0000), $isunknown(4'b10x0)); end endmodule
