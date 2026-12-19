// struct members may carry a random qualifier (18.4)
typedef struct {
  rand bit i;
  randc integer b[3:0];
  int plain;
} rs;
module t;
  rs s;
  initial begin
    s.i = 1;
    s.b[2] = 7;
    s.plain = 3;
    $display("%0d %0d %0d", s.i, s.b[2], s.plain);
  end
endmodule
