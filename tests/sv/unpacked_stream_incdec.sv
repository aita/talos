module top;
  typedef struct { int a; logic [7:0] b; int arr[3]; } us_t;
  typedef int arr4_t[4];
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } ps_t;
  us_t s, t;
  arr4_t x;
  us_t sa[2];
  int i, j, y;
  logic [7:0] v;
  logic [5:0] six;
  logic [31:0] word;
  logic [2:0] p3, q3;
  logic [15:0] h;
  byte bb[4];
  initial begin
    s.a = 5; s.b = 8'h3c; s.arr[0] = 1; s.arr[1] = 2; s.arr[2] = 3;
    t = s;
    t.arr[1] = 20;
    $display("s.a=%0d s.b=%h s.arr=%0d %0d %0d t.arr1=%0d", s.a, s.b, s.arr[0], s.arr[1], s.arr[2], t.arr[1]);
    s = '{a: 7, b: 8'hff, arr: '{4, 5, 6}};
    $display("s.a=%0d s.b=%h s.arr2=%0d", s.a, s.b, s.arr[2]);
    x = '{9, 8, 7, 6};
    $display("x=%0d %0d %0d %0d", x[0], x[1], x[2], x[3]);
    sa[1].a = 42; sa[1].arr[2] = 43;
    $display("sa1=%0d %0d", sa[1].a, sa[1].arr[2]);
    // ++ / -- in expressions
    i = 5;
    y = i++ + 1;
    $display("i=%0d y=%0d", i, y);
    y = ++i * 2;
    $display("i=%0d y=%0d", i, y);
    j = i--;
    $display("i=%0d j=%0d", i, j);
    x[i++ - 5] = 77;
    $display("i=%0d x=%0d %0d %0d %0d", i, x[0], x[1], x[2], x[3]);
    for (int k = 0; k < 3; k++) y += k;
    $display("y=%0d", y);
    // streaming
    v = 8'b00110101;
    $display("rev=%b", {<<{v}});
    six = 6'b110101;
    $display("rev4=%b", {<<4{six}});
    word = {<<8{"ABCD"}};
    $display("bytes=%h", word);
    word = {<<16{32'h41424344}};
    $display("halves=%h", word);
    $display("rr=%b", {<<2{{<<{4'b1101}}}});
    $display("rshift=%h", {>>{8'hab, 8'hcd}});
    {>>{p3, q3}} = 6'b101011;
    $display("p3=%b q3=%b", p3, q3);
    {<<{p3, q3}} = 6'b101100;
    $display("p3=%b q3=%b", p3, q3);
    {<<8{h}} = 16'h1234;
    $display("h=%h", h);
    word = {<<byte{8'h01, 8'h02, 8'h03, 8'h04}};
    $display("byteswap=%h", word);
  end
endmodule
