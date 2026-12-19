// garbage collection: events, semaphores, mailboxes and processes whose only
// reference is a message in a mailbox survive collections, whatever the
// message type is
class Junk;
  Junk next;
endclass

typedef struct { event e; int tag; } msg_t;

module top;
  mailbox #(event) mbe = new;
  mailbox mbu = new;
  mailbox #(msg_t) mbs = new;
  mailbox #(semaphore) mbsem = new;
  mailbox #(mailbox) mbmb = new;
  mailbox #(process) mbp = new;
  Junk j;
  int ok = 1;
  int fired = 0;

  task automatic churn(int n);
    repeat (n) begin
      j = new;
      j.next = new;
      j.next.next = j;
    end
  endtask

  // the mailboxes get the only references: the automatic locals die here
  task automatic fill();
    event a, b, c;
    msg_t m;
    semaphore s;
    mailbox inner;
    mbe.put(a);
    mbu.put(b);
    m.e = c; m.tag = 7;
    mbs.put(m);
    s = new(2); mbsem.put(s);
    inner = new; inner.put(42); mbmb.put(inner);
    mbp.put(process::self());
    a = null; b = null; c = null; m.e = null; s = null; inner = null;
  endtask

  initial begin
    msg_t r;
    semaphore s2;
    mailbox inner2;
    process p2;
    event g2, g4;
    fill();
    churn(60000);
    // new events and objects must not reuse the slots of the stored ones
    repeat (50) begin event x; Junk jj = new; end
    mbe.get(g4);
    fork
      begin @(g4); fired++; end
      begin #1; ->g4; end
    join
    mbu.get(g2);
    fork
      begin @(g2); fired++; end
      begin #1; ->g2; end
    join
    mbs.get(r);
    fork
      begin @(r.e); fired++; end
      begin #1; ->r.e; end
    join
    if (r.tag != 7) ok = 0;
    mbsem.get(s2);
    if (!s2.try_get(2)) ok = 0;
    mbmb.get(inner2);
    begin int v; inner2.get(v); if (v != 42) ok = 0; end
    mbp.get(p2);
    if (p2.status() != process::RUNNING) ok = 0;
    $display("fired=%0d ok=%0d", fired, ok);
    $finish;
  end
endmodule
