// an unknown `begin_keywords version specifier is an error
`begin_keywords "1364-2003"
module t;
  initial $display("not reached");
endmodule
`end_keywords
