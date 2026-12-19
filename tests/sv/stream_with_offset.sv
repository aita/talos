// streaming unpack (IEEE 1800-2017 11.4.14.4): a `with [range]` item on a
// dynamic array or queue starting at a non-zero index (the container is
// resized to end with the range, the elements before it are kept), and
// multi-dimensional unpacked arrays among several targets
module top;
  byte q[$];
  byte d[];
  shortint s;
  int n;
  initial begin
    q = '{9, 9, 9, 9, 9, 9};
    {>> {s, q with [2:3]}} = 32'hAAAA_1122;
    $display("%h %p", s, q);
    q = '{9};
    {>> {s, q with [2:3]}} = 32'hAAAA_1122;
    $display("%h %p", s, q);
    d = '{9, 9, 9, 9, 9, 9};
    {>> {s, d with [2+:2]}} = 32'hAAAA_1122;
    $display("%h %p", s, d);
    d = '{9};
    {>> {s, d with [2+:2]}} = 32'hAAAA_1122;
    $display("%h %p", s, d);
    // the range uses a target unpacked before it
    {>> byte {n, d with [n -: 2]}} = 48'h0000_0003_5566;
    $display("%0d %p", n, d);
  end
endmodule

module top2;
  byte m[2][2];
  byte m3[2][2][2];
  shortint s;
  byte b;
  initial begin
    #1;
    {>> {s, m, b}} = 56'h1122_0a0b_0c0d_33;
    $display("%h %p %h", s, m, b);
    {<< 8 {m3, s}} = 80'h0102030405060708_aabb;
    $display("%p %h", m3, s);
    m = '{'{0, 0}, '{0, 0}};
    {>> {s, m with [1:1]}} = 32'hAAAA_1122;
    $display("%h %p", s, m);
  end
endmodule
