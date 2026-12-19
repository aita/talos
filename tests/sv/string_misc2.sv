// string features: s[i] reads and writes, itoa/hextoa/octtoa/bintoa/realtoa,
// putc, atoi/atohex/atobin/atooct/atoreal, replication with a variable
// count, $swrite/$sformat, enum .name without parentheses and on a
// function result, long strings (> 128 characters)
typedef enum { RED, GREEN = 5, BLUE } color_e;
class Paint;
  color_e c = BLUE;
  function color_e get(); return c; endfunction
endclass
module top;
  string s, t, u;
  int n, pos;
  byte ch;
  color_e col = GREEN;
  Paint p = new;
  initial begin
    s = "uvm_pkg.abc";
    pos = s.len() - 1;
    ch = s[pos];
    while (pos > 0 && s[pos] != ".") pos--;
    $display("last=%c dot at %0d", ch, pos);
    s[0] = "U";
    s.putc(1, "V");
    $display("%s %c%c", s, s[1], s[2]);
    t.itoa(-42);    $display("itoa %s", t);
    t.hextoa(255);  $display("hextoa %s", t);
    t.octtoa(8);    $display("octtoa %s", t);
    t.bintoa(5);    $display("bintoa %s", t);
    t.realtoa(2.5); $display("realtoa %s", t);
    t = "123xyz"; $display("atoi %0d", t.atoi());
    t = "ff";     $display("atohex %0d", t.atohex());
    t = "101";    $display("atobin %0d", t.atobin());
    t = "17";     $display("atooct %0d", t.atooct());
    t = "3.25";   $display("atoreal %f", t.atoreal());
    n = 3;
    u = {n{"ab"}};
    $display("repl %s", u);
    $swrite(u, "%0d-%s", 7, "x");
    $display("swrite %s", u);
    $sformat(u, "<%0h>", 171);
    $display("sformat %s", u);
    $display("enum %s %s", col.name, p.get().name());
    u = "";
    repeat (40) u = {u, "abcd"};
    $display("long %0d %s", u.len(), u.substr(150, 159));
    $finish;
  end
endmodule
