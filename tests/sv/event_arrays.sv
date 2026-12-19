// (hand-checked against IEEE 1800-2017 15.5; Verilator 5.020 crashes on it)
// event arrays: module arrays, class property arrays, queues and dynamic
// arrays of events (->e[i], @(e[i]), wait(e[i].triggered))
class Chan;
  event ev[4];
  event q[$];
  event d[];
  int n;
  function new(); q.push_back(ev[0]); d = new[2]; endfunction
  task waiter(int i); @(ev[i]); n += i; $display("%0t ev[%0d] seen n=%0d", $time, i, n); endtask
  function void fire(int i); -> ev[i]; endfunction
endclass
module t;
  event me[2][3];
  event mq[$];
  Chan c;
  initial begin
    c = new;
    mq.push_back(me[0][0]);
    mq.push_back(me[0][0]);
    fork
      c.waiter(1);
      c.waiter(3);
      begin @(c.ev[2]); $display("%0t c.ev[2] seen", $time); end
      begin wait (c.ev[3].triggered); $display("%0t c.ev[3].triggered", $time); end
      // c.q[1] does not exist yet: wait until it does (a wait on a
      // nonexistent element waits on null, never triggered)
      begin wait (c.q.size() == 2); @(c.q[1]); $display("%0t c.q[1] seen", $time); end
      begin @(c.d[1]); $display("%0t c.d[1] seen", $time); end
      begin @(me[1][2]); $display("%0t me[1][2] seen", $time); end
      begin wait (me[0][1].triggered); $display("%0t me[0][1].triggered", $time); end
      begin @(mq[1]); $display("%0t mq[1] seen", $time); end
    join_none
    #1 c.fire(1);
    #1 -> c.ev[2];
    #1 c.fire(3);
    c.q.push_back(c.ev[0]);
    #1 -> c.q[1];
    #1 -> c.d[1];
    #1 -> me[1][2];
    #1 -> me[0][1];
    #1 -> mq[1];
    #1 $display("%0t %0d %0d %0d", $time, c.ev[3].triggered, c.q.size(), c.d.size());
  end
endmodule
