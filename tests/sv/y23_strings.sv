// Triple-quoted strings (IEEE 1800-2023 5.9): newlines and quotes need no
// escape; the line numbers after them stay right.
`define SHOW(x) $display("[%s]", x)
`define TXT """m "q"
n"""
module t;
  string s;
  localparam string P = """""";
  // a comment with """ in it
`ifdef NOT_DEFINED
  """ inactive "text"
  `endif is still text """
`endif
  initial begin
    s = """one "two"
three \
four\tx""";
    $display("%s|%0d", s, s.len());
    $display("""%0d "is" %s""", 3, """a,b)""");
    `SHOW("""x, (y" """);
    `SHOW(`TXT);
    $display("empty %0d %0d", P.len(), $bits("""ab"""));
    $display("" , "plain");
    $display("line %0d", `__LINE__);
  end
endmodule
