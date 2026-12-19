// An assignment pattern as an operand of ?: takes its type from the
// assignment target (IEEE 1800-2017 10.9).
typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t;
module t;
  s_t x, y;
  logic sel;
  s_t w;
  assign y = sel ? '{a: 4'h1, b: 4'h2} : (x.a == 0 ? '0 : '{default: 4'hf});
  initial begin
    sel = 1; x = '0;
    #1 $display("%h", y);
    sel = 0;
    #1 $display("%h", y);
    x.a = 1;
    #1 $display("%h", y);
    w = sel ? '{4'h3, 4'h4} : '{default: 0};
    $display("%h", w);
  end
endmodule
