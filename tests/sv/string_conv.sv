// Conversions between strings and integral values, string comparisons
// with literals and integral operands, string-typed ?:, case and inside,
// string parameters and constant functions.
module top;
  typedef enum { RED, GREEN, BLUE } color_t;
  localparam string P = "param";
  localparam string LONGP = {P, "-", P, "-", P};
  function automatic string cf(int n);
    string r = "";
    for (int i = 0; i < n; i++) r = {r, "ab"};
    return r;
  endfunction
  localparam string CP = cf(1500);
  parameter Q = P;

  string s, t;
  bit [31:0] v32;
  logic [7:0] b;
  bit [63:0] v64;
  color_t c;
  int n;
  initial begin
    s = "hello";
    v32 = 32'(s);                  // the last 4 characters
    $display("v32=%h %s", v32, v32);
    v64 = 64'(s);
    $display("v64=%h", v64);
    t = 32'h41424344;
    $display("t=%s len=%0d", t, t.len());
    t = 16'h0041;                  // NUL bytes are dropped
    $display("t=[%s] len=%0d", t, t.len());
    t = string'(24'h616263);
    $display("cast=%s", t);
    b = s[1];
    $display("b=%c %0d", b, s[4]);
    $display("eq lit %0d %0d %0d", s == "hello", "hello" == s, s != "hellO");
    $display("rel %0d %0d %0d %0d", s < "help", s > "hel", s <= "hello", "abc" >= s);
    $display("cond [%s] [%s]", (n == 0) ? s : "other", (n == 1) ? s : "other");
    n = 0;
    $display("cond2 [%s]", n ? "x" : {s, "!"});
    $display("inside %0d %0d", s inside {"a", "hello"}, s inside {"a", "b"});
    case (s)
      "hel": $display("case hel");
      "hello": $display("case hello");
      default: $display("case default");
    endcase
    $display("fmt %s|%10s|%-8s|%0d", s, s, s, s.len());
    $display("P=%s LONGP=%s CP.len=%0d Q=%s", P, LONGP, CP.len(), Q);
    c = BLUE;
    t = c.name();
    $display("enum %s %0d", t, t.len());
    t = {c.name(), "/", c.first().name()};
    $display("enum2 %s", t);
    s = "";
    $display("empty [%s] %0d %0d", s, s.len(), s == "");
    s = "x";
    t = {3{"ab"}};
    $display("repl %s %0d", t, t.len());
    n = 2;
    t = {n{s}};
    $display("repl2 %s", t);
    t.itoa(-1234);
    $display("itoa %s", t);
    t.hextoa(255);
    $display("hextoa %s", t);
    t.bintoa(5);
    $display("bintoa %s", t);
    t = "  42abc";
    $display("atoi %0d atohex %0h", t.atoi(), t.atohex());
    t = "3.25e1";
    $display("atoreal %g", t.atoreal());
    t = "AbC";
    $display("icompare %0d compare %0d", t.icompare("abc"), t.compare("AbC"));
    t.putc(1, "z");
    $display("putc %s %c", t, t.getc(1));
    $display("substr [%s] [%s]", t.substr(1, 2), t.substr(2, 1));
    $finish;
  end
endmodule
