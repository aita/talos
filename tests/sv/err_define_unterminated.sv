// rejected: a macro text with an unterminated string literal (IEEE 1800-2017 22.5.1)
`define first_half "start of string
module top;
  initial $display(`first_half end of string");
endmodule
