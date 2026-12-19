module t; logic [7:0] v=8'd5; logic signed [7:0] s=-5; logic [11:0] x=12'hz3x;
initial begin $display("[%d][%0d][%5d][%b][%0b][%h][%o]", v, v, v, v, v, v, v); $display("[%d][%0d][%h]", s, s, s);
 $display("[%h][%b][%d]", x, x, x); $display("%s|%c", "hi", 8'h41); $display("pct %% %m");
 $display(v, , s); $write("no newline "); $display("done"); $displayh(v); end endmodule
