typedef enum logic [1:0] {A, B=2, C} st_t; typedef logic [7:0] byte_t;
module t; st_t s; byte_t b;
initial begin s=A; $display("%0d", s); s=C; $display("%0d", s); b=8'hFE; $display("%h %0d", b, $bits(byte_t)); end endmodule
