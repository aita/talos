// a string literal assigned to an unpacked array of bytes (IEEE 1800-2017
// 5.9): one character per element from the left, zero-padded or truncated
module top;
  byte desc [3:0] = "AB\n";
  byte asc [0:3];
  bit [7:0] uns [4];
  byte two [0:1][0:2] = '{"xy", "pqrs"};
  byte unsigned tr [0:1];
  assign asc = "AB";
  initial begin
    #1;
    uns = "hello";
    tr = "ABC";
    foreach (desc[i]) $write("%02h ", desc[i]);
    $display("");
    foreach (asc[i]) $write("%02h ", asc[i]);
    $display("");
    foreach (uns[i]) $write("%02h ", uns[i]);
    $display("");
    foreach (two[i, j]) $write("%02h ", two[i][j]);
    $display("");
    foreach (tr[i]) $write("%02h ", tr[i]);
    $display("");
  end
endmodule
