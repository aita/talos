// %t with values wider than 64 bits, huge precisions, flags, and $sformat /
// $sformatf using the time unit of the calling scope
`timescale 1ns/1ps
module t;
  reg [255:0] value;
  reg [8*1024-1:0] text;
  reg [8*100-1:0] dec;
  integer fails = 0;
  task chk(input [8*1024-1:0] got, input [8*1024-1:0] exp, input integer line);
    if (got != exp) begin $display("FAIL line %0d: got '%0s' want '%0s'", line, got, exp); fails = fails + 1; end
  endtask
  initial begin
    value = {256{1'b1}};
    $sformat(dec, "%0d", value);
    $sformat(text, "%t", value);                      chk(text, {dec, "000"}, 17);
    $timeformat(-9, 0, " ns", 0);
    $sformat(text, "%0t", value);                     chk(text, {dec, " ns"}, 19);
    $timeformat(-6, 0, " us", 0);
    $sformat(text, "%0t", 64'd123456);                chk(text, "123 us", 21);
    $sformat(text, "%0t", 64'd123500);                chk(text, "123 us", 22);
    $sformat(text, "%0t", 64'd122500);                chk(text, "122 us", 23);
    $timeformat(-9, 400, " ns", 0);
    $sformat(text, "%t", 1234);                       chk(text, {"1234.", {400{"0"}}, " ns"}, 25);
    $sformat(text, "%.450t", 2.5);                    chk(text, {"2.5", {449{"0"}}, " ns"}, 26);
    $sformat(text, "%.5t", 2.5);                      chk(text, "2.50000 ns", 27);
    $timeformat(-9, 0, "", 0);
    $sformat(text, "%0700t", 64'd77);                 chk(text, {{698{"0"}}, "77"}, 29);
    $sformat(text, "%700t", 64'd77);                  chk(text, {{698{" "}}, "77"}, 30);
    $sformat(text, "%-700t", 64'd77);                 chk(text, {"77", {698{" "}}}, 31);
    $timeformat(-9, 2, " ns", -1000);
    $sformat(text, "%t", 64'd1);                      chk(text, "1.00 ns", 33);
    text = $sformatf("%t", 64'd5);                    chk(text, "5.00 ns", 34);
    if (fails == 0) $display("PASSED");
  end
endmodule
