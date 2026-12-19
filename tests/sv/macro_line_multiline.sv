// `__LINE__ in a macro call spanning several lines: the line of the closing
// parenthesis, as iverilog and Verilator report it (the standard does not say)
`define SHOW(a, b) $display("%0d %0d", `__LINE__, a + b)
`define ONE $display("one %0d", `__LINE__)
module t;
  initial begin
    `SHOW(1,
          2);
    `SHOW(
      3,
      4
    );
    `ONE;
    $display("%0d", `__LINE__);
  end
endmodule
