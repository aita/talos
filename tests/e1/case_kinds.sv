module t; logic [3:0] x; integer k;
initial begin for (k=0;k<4;k++) begin x = k==3 ? 4'b1x0z : k*5;
 case (x) 4'd0: $display("zero"); 4'd5, 4'd10: $display("five/ten"); default: $display("def %b", x); endcase
 casez (x) 4'b1???: $display("z:1???"); 4'b01??: $display("z:01??"); default: $display("z:def"); endcase
 casex (x) 4'b1x0x: $display("x:hit"); default: $display("x:def"); endcase end end endmodule
