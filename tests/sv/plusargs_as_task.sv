// talos-flags: +show=1 +n=25 +h=1f
// $value$plusargs / $test$plusargs called as tasks or through void'(),
// and a field width in the conversion (%0b, %0d), as iverilog does.
module t;
  initial begin
    logic s;
    int n, h;
    void'($value$plusargs("show=%0b", s));
    $value$plusargs("n=%0d", n);
    void'($value$plusargs("h=%H", h));
    $test$plusargs("show");
    $display("%b %0d %0d %0d", s, n, h, $test$plusargs("nope"));
  end
endmodule
