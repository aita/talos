// mailbox/semaphore blocking order, wait_order (pass, fail, default error)
class Pkt; int id; function new(int i); id = i; endfunction endclass
module t;
  mailbox mb = new;  // unbounded, untyped
  mailbox #(Pkt) pm = new(1);
  semaphore s = new(0);
  event a, b, c;
  int x; Pkt p;
  initial begin
    // FIFO order of blocked getters
    fork
      begin mb.get(x); $display("g1 %0d %0t", x, $time); end
      begin #1 mb.get(x); $display("g2 %0d %0t", x, $time); end
      begin #2 mb.put(10); mb.put(20); end
    join
    // bounded put blocks
    fork
      begin pm.put(new(1)); $display("put1 %0t", $time); pm.put(new(2)); $display("put2 %0t", $time); end
      begin #5 pm.get(p); $display("got %0d %0t", p.id, $time); #5 pm.get(p); $display("got %0d %0t", p.id, $time); end
    join
    // semaphore: waiters for more keys
    fork
      begin s.get(2); $display("s2 %0t", $time); end
      begin #1 s.get(1); $display("s1 %0t", $time); end
      begin #2 s.put(1); #2 s.put(2); end
    join
    // wait_order
    fork
      begin wait_order(a, b, c) $display("order ok %0t", $time); else $display("order bad %0t", $time); end
      begin #1 ->a; #1 ->b; #1 ->c; end
    join
    fork
      begin wait_order(a, b, c) $display("order ok %0t", $time); else $display("order bad %0t", $time); end
      begin #1 ->a; #1 ->c; #1 ->b; end
    join
    fork
      wait_order(a, b);
      begin #1 ->b; #1 ->a; end
    join
    // peek doesn't remove
    mb.put(5); mb.peek(x); $display("peek %0d num %0d", x, mb.num());
    $display("try_get %0d", mb.try_get(x));
    $display("try_get empty %0d", mb.try_get(x));
  end
endmodule
