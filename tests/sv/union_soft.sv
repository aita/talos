// A soft packed union (IEEE 1800-2023 7.3.1): members may have different
// widths; the union is as wide as its widest member and narrower members
// are right-justified.
// Neither iverilog 12 nor Verilator 5.020 parses soft unions.
module top;
  typedef union soft packed { logic [7:0] b; logic [3:0] n; logic [15:0] h; } u_t;
  u_t u;
  initial begin
    u.h = 16'h1234;
    $display("%0d %h %h %h", $bits(u), u.b, u.n, u.h);
    u.n = 4'hf;
    $display("%h", u.h);
  end
endmodule
