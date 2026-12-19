// process::suspend() / resume() (IEEE 1800-2017 9.7): status, delays that
// expire while suspended, events missed while suspended, wait conditions,
// self-suspension, kill and await
module top;
  process p, q, r;
  event e;
  int x = 0;
  logic go = 0;
  initial begin
    p = process::self();
    #10 $display("%0t: p after delay", $time);
    @(e) $display("%0t: p got e", $time);
    wait (go) $display("%0t: p saw go", $time);
    p.suspend();
    $display("%0t: p continues after its self-suspension", $time);
  end
  initial begin
    q = process::self();
    forever begin
      #1 x++;
    end
  end
  initial begin
    #2;
    $display("%0t: p=%s q=%s", $time, p.status().name(), q.status().name());
    p.suspend();
    p.suspend();
    $display("%0t: p=%s", $time, p.status().name());
    #20 $display("%0t: p still suspended %s", $time, p.status().name());
    p.resume();
    $display("%0t: p=%s", $time, p.status().name());
    #1;
    // p waits for e: suspend, trigger e, resume: p waits again
    p.suspend();
    -> e;
    #1 p.resume();
    #1 $display("%0t: p=%s (missed e)", $time, p.status().name());
    -> e;
    #1;
    // wait(go) satisfied while suspended: continues at resume
    p.suspend();
    go = 1;
    #1 $display("%0t: p=%s", $time, p.status().name());
    p.resume();
    #1 $display("%0t: p=%s", $time, p.status().name());
    p.resume();
    #1 $display("%0t: p=%s", $time, p.status().name());
    // q: suspend a running loop, count stops
    q.suspend();
    x = 0;
    #5 $display("%0t: x=%0d q=%s", $time, x, q.status().name());
    q.kill();
    $display("%0t: q=%s", $time, q.status().name());
    q.resume();
    $display("%0t: q=%s", $time, q.status().name());
    fork begin r = process::self(); r.suspend(); $display("%0t: r ran", $time); end join_none
    #1 $display("%0t: r=%s", $time, r.status().name());
    fork begin #3 r.resume(); end join_none
    r.await();
    $display("%0t: r=%s", $time, r.status().name());
    $finish;
  end
endmodule
