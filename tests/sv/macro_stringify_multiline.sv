// `" ... `" strings in a macro body made from an actual argument written
// on several lines (IEEE 1800-2017 22.5.1): the string literal does not
// take the line break (here it becomes a space), and the lines after the
// macro use keep their numbers
`define check(val, exp) \
    if (val !== exp) $display(`"FAILED: val`"); \
    else $display(`"ok: `\`"val`\`"`");
module t;
  int a = 1, b = 2;
  initial begin
    `check({a,
b}, 64'h100000002)
    `check(a +
b, 4)
    $display("%0d", `__LINE__);
  end
endmodule
