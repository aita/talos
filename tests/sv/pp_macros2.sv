// preprocessor: default macro arguments, `` token pasting, `" and `\`"
// in macro bodies, `// ... \` comments inside multi-line macros, sized
// literals built from a macro, __LINE__ in an expanded macro, `undefineall
`define WIDTH 8
`define MSG(id, txt = "default text", sev = 1) \
  $display("[%s] %s (level %0d)", `"id`", txt, sev);
`define DECL(name, n) int name``_``n = n; // pasted name \
  int name``_twice = 2 * n;
`define QUOTED(x) $display(`"value of x is `\`"%0d`\`"`", x);
`define LINE_IS $display("line %0d", `__LINE__);
`define NESTED(a, b) `MSG(a, b)
module top;
  `DECL(cnt, 3)
  logic [`WIDTH-1:0] v = `WIDTH'hA5;
  initial begin
    `MSG(INFO)
    `MSG(WARN, "explicit", 2)
    `MSG(ERR, , 3)
    `NESTED(N, "nested call")
    $display("%0d %0d", cnt_3, cnt_twice);
    `QUOTED(cnt_3)
    $display("%h %0d", v, $bits(v));
    `LINE_IS
    $finish;
  end
endmodule
`undefineall
`ifdef WIDTH
  `error "WIDTH still defined"
`endif
