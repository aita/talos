// built-in classes: mailbox (bounded / unbounded / parameterized),
// semaphore, process; class tasks with timing called from threads;
// waiting on class properties
class Packet;
  int id;
  bit [7:0] data;
  function new(int i);
    id = i;
    data = i * 3;
  endfunction
endclass

class Producer;
  mailbox #(Packet) mb;
  int n;
  function new(mailbox #(Packet) m, int n);
    mb = m;
    this.n = n;
  endfunction
  task run();
    Packet p;
    for (int i = 0; i < n; i++) begin
      p = new(i);
      #2 mb.put(p);
      $display("t=%0t put %0d (num=%0d)", $time, i, mb.num());
    end
  endtask
endclass

class Flag;
  bit done;
  int hits;
endclass

module top;
  mailbox #(Packet) mb = new(2);
  mailbox #(int) plain = new;
  semaphore sem = new(1);
  Producer prod;
  Packet got;
  Flag f = new;
  int x, y, r;
  process p1;
  std::semaphore s2;
  task automatic worker(int id, int dly);
    sem.get();
    $display("t=%0t worker %0d has the key", $time, id);
    #dly;
    sem.put();
  endtask
  initial begin
    prod = new(mb, 5);
    fork
      prod.run();
      begin
        #9;
        repeat (5) begin
          mb.get(got);
          $display("t=%0t got id=%0d data=%0d", $time, got.id, got.data);
          #1;
        end
      end
    join
    plain.put(17);
    plain.put(-3);
    r = plain.try_get(x);
    $display("try_get r=%0d x=%0d num=%0d", r, x, plain.num());
    r = plain.try_peek(y);
    $display("try_peek r=%0d y=%0d num=%0d", r, y, plain.num());
    plain.get(y);
    r = plain.try_get(x);
    $display("empty try_get r=%0d", r);
    r = mb.try_put(got);
    $display("try_put r=%0d", r);
    r = mb.try_put(got);
    r = mb.try_put(got);
    $display("full try_put r=%0d num=%0d", r, mb.num());
    fork
      worker(1, 5);
      worker(2, 3);
      worker(3, 1);
    join
    $display("t=%0t try_get=%0d", $time, sem.try_get(2));
    s2 = new(0);
    fork
      begin
        s2.get(2);
        $display("t=%0t got 2 keys", $time);
      end
      begin
        #4 s2.put(1);
        #4 s2.put(1);
      end
    join
    fork
      begin
        wait (f.done);
        $display("t=%0t flag seen hits=%0d", $time, f.hits);
      end
      begin
        #3 f.hits = 5;
        #3 f.done = 1;
      end
    join
    fork
      begin
        p1 = process::self();
        #100 $display("not reached");
      end
      begin
        #1;
        $display("status running=%0d", p1.status() == process::WAITING);
        p1.kill();
        $display("status killed=%0d", p1.status() == process::KILLED);
      end
    join
    $display("t=%0t done", $time);
    $finish;
  end
endmodule
