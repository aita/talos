// A vector net that changes to a value with some x/z bits takes the rise
// delay (IEEE 1364-2005 6.1.3, 1800-2017 10.3.3). iverilog uses the longest
// per-bit delay instead, so the expected output is checked in.
module t;
  reg [3:0] v;
  wire [3:0] n;
  assign #(2,5,7) n = v;
  initial begin
    $monitor("%0t n=%b", $time, n);
    v = 4'b0001; #10;
    v = 4'b00x1; #10;
    v = 4'b0000; #10;
    v = 4'bzzzz; #10;
    v = 4'b0z10; #10;
    v = 4'bxxxx; #10;
    $finish;
  end
endmodule
