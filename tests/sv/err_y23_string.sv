// rejected: a triple-quoted string without an end (IEEE 1800-2023 5.9)
module t;
  string s = """abc" "";
  initial ;
endmodule
