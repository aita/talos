// a replication of string literals is a vector of 8 bits per character
module t;
  reg [8*10-1:0] dec; reg [8*100-1:0] text; string s;
  initial begin
    dec = "1234567890";
    $display("%h %0d", {4{" "}}, $bits({4{" "}}));
    $display("%0d", $bits({dec, {4{" "}}}));
    text = {dec, {4{" "}}};
    $display("%0d %0d", text != {dec, {4{" "}}}, text == {dec, "    "});
    $display("%h", {2{"ab"}});
    s = {3{"xy"}};
    $display("%s %0d", s, s.len());
  end
endmodule
