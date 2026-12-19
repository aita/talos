// A continuous assignment or always_comb calling a static function: the
// function's static variables (here a loop counter) are not inputs of the
// caller (IEEE 1800-2017 9.2.2.2.1), so writing them inside the call does
// not wake the caller again (this used to loop forever).
module top;
  reg [7:0] v;
  function [15:0] fl(input [7:0] a);
    integer i;
    begin
      fl = 0;
      for (i = 0; i < 8; i = i + 1)
        if (a[i]) fl = fl + i;
    end
  endfunction
  function [7:0] cnt(input [7:0] a);
    reg [7:0] n;
    begin
      n = 0;
      while (n < a[2:0]) n = n + 1;
      cnt = n + a;
    end
  endfunction
  wire [15:0] w = fl(v);
  wire [7:0] u;
  assign u = cnt(v) ^ fl(v);
  reg [15:0] c;
  always_comb c = fl(v) + cnt(v);
  initial begin
    v = 5;
    #1 $display("%0d %0d %0d", w, u, c);
    v = 8'b1010_0111;
    #1 $display("%0d %0d %0d", w, u, c);
    v = 0;
    #1 $display("%0d %0d %0d", w, u, c);
    $finish;
  end
endmodule
