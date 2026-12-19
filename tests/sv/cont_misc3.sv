// queues, dynamic and associative arrays: reduction methods, find_last,
// shuffle, equality, ?: between containers, streaming into a queue,
// wildcard-key and integer-key associative arrays
module top;
  bit [7:0] q[$], r[$], e[$];
  int d[], d2[];
  int wa[*];
  int ia[bit [3:0]];
  int found[$];
  bit [7:0] bytes[$];
  bit sel;
  initial begin
    q = '{8'h0f, 8'h3c, 8'hf0, 8'h3c};
    $display("and=%h or=%h xor=%h sum=%0d", q.and(), q.or(), q.xor(), q.sum() with (int'(item)));
    found = q.find_last_index with (item == 8'h3c);
    $display("last index of 3c: %p", found);
    r = q.find_last with (item < 8'h40);
    $display("last below 40: %p", r);
    r = q.find_last with (item > 8'hf0);
    $display("none: size=%0d", r.size());
    r = q;
    r.shuffle();
    r.sort();
    e = q;
    e.sort();
    $display("shuffle keeps the elements: %0d", r == e);
    $display("q==r %0d q!=r %0d q==q %0d", q == r, q != r, q == q);
    d = '{1, 2, 3};
    d2 = '{1, 2, 3};
    $display("d==d2 %0d", d == d2);
    d2[2] = 4;
    $display("d==d2 %0d d!=d2 %0d", d == d2, d != d2);
    d2 = new[2](d);
    $display("d==d2 %0d (sizes differ)", d == d2);
    sel = 1;
    r = sel ? q : e;
    $display("?: picks q: %p", r);
    sel = 0;
    r = sel ? q : e;
    $display("?: picks e: %p", r);
    bytes = {>>8{32'hdeadbeef}};
    $display("streamed: %p", bytes);
    bytes = {<<8{32'hdeadbeef}};
    $display("reversed: %p", bytes);
    wa[5] = 50;
    wa[64'd1 << 40] = 7;
    wa[3] = 30;
    $display("wildcard: num=%0d exists(3)=%0d", wa.num(), wa.exists(3));
    foreach (wa[k]) $display("  wa[%0d]=%0d", k, wa[k]);
    ia[4'hf] = 1;
    ia[4'h2] = 2;
    ia[4'h7] = 3;
    $display("first..last of a 4-bit key:");
    foreach (ia[k]) $display("  ia[%0d]=%0d", k, ia[k]);
  end
endmodule
