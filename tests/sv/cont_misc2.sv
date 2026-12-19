// containers: streaming to/from queues, container equality, foreach over
// several dimensions of a container and over nested expressions,
// `q.sort with`, associative arrays with keys wider than 64 bits, function
// output arguments used inside expressions, static initialization order
class Item;
  int vals[$];
  function new(int n); for (int i = 0; i < n; i++) vals.push_back(i * i); endfunction
endclass
class Reg;
  static int order[$];
  static function int note(int x); order.push_back(x); return x; endfunction
endclass
int s1 = Reg::note(1);
int s2 = Reg::note(2);
module top;
  byte bq[$];
  bit [7:0] bits8[$];
  int q1[$], q2[$];
  int m[2][$];
  bit [95:0] wide_key;
  string wa[bit [95:0]];
  Item items[2];
  int r, o;
  function automatic int div(int a, int b, output int rem);
    rem = a % b;
    return a / b;
  endfunction
  initial begin
    int packed_val;
    packed_val = 32'h11223344;
    bq = {>>{packed_val}};
    $display("bq=%p", bq);
    bits8 = {<<8{packed_val}};
    $display("bits8 size=%0d first=%h", bits8.size(), bits8[0]);
    packed_val = 0;
    {>>{packed_val}} = bq;
    $display("back=%h", packed_val);
    q1 = '{1, 2, 3};
    q2 = '{1, 2, 3};
    $display("eq=%0d", q1 == q2);
    q2.push_back(4);
    $display("eq=%0d ne=%0d", q1 == q2, q1 != q2);
    m[0] = '{5, 6};
    m[1] = '{7};
    foreach (m[i, j]) $display("m[%0d][%0d]=%0d", i, j, m[i][j]);
    items[0] = new(2);
    items[1] = new(3);
    foreach (items[1].vals[k]) $display("items[1].vals[%0d]=%0d", k, items[1].vals[k]);
    q1 = '{3, -1, 2};
    q1.sort with (item < 0 ? -item * 10 : item);
    $display("sorted=%p", q1);
    wide_key = 96'h1_0000_0000_0000_0000_0005;
    wa[wide_key] = "big";
    wa[96'd5] = "small";
    $display("wa size=%0d big=%s small=%s", wa.num(), wa[wide_key], wa[5]);
    r = div(17, 5, o) + 100;
    $display("r=%0d o=%0d", r, o);
    $display("order=%p", Reg::order);
    $finish;
  end
endmodule
