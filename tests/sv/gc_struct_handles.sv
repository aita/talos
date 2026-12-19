// garbage collection: events and class handles stored inside structs (in
// variables, queues, associative arrays, fixed arrays and class properties)
// survive collections
class Junk; Junk next; endclass
class Box; int id; function new(int i); id=i; endfunction endclass
typedef struct { event e; int tag; Box b; } msg_t;
class Hold; msg_t m; endclass

module top;
  Hold hold;
  msg_t sv;
  msg_t sq[$];
  msg_t sa[int];
  msg_t sfix[2];
  event eq[$];
  event ea[int];
  Junk j;
  int fired=0, ok=1;
  task automatic churn(int n);
    repeat (n) begin j = new; j.next = new; j.next.next = j; end
  endtask
  task automatic setup();
    msg_t m;
    event x, y;
    m.e = x; m.tag = 1; m.b = new(5); sv = m;
    m.e = y; m.tag = 2; m.b = new(6); sq.push_back(m);
    begin event z; m.e = z; end m.tag = 3; m.b = new(7); sa[4] = m;
    begin event z; m.e = z; end m.tag = 4; m.b = new(8); sfix[1] = m;
    begin event z; hold = new; m.e = z; m.tag = 9; m.b = new(9); hold.m = m; end
    begin event z; eq.push_back(z); end
    begin event z; ea[3] = z; end
  endtask
  initial begin
    setup();
    churn(60000);
    fork begin @(sv.e); fired++; end begin #1 ->sv.e; end join
    fork begin @(sq[0].e); fired++; end begin #1 ->sq[0].e; end join
    fork begin @(sa[4].e); fired++; end begin #1 ->sa[4].e; end join
    fork begin @(sfix[1].e); fired++; end begin #1 ->sfix[1].e; end join
    fork begin @(eq[0]); fired++; end begin #1 ->eq[0]; end join
    fork begin @(ea[3]); fired++; end begin #1 ->ea[3]; end join
    fork begin @(hold.m.e); fired++; end begin #1 ->hold.m.e; end join
    begin Box t; t = hold.m.b; if (t.id != 9) ok = 0; t=sv.b; if (t.id!=5) ok=0; t=sq[0].b; if (t.id!=6) ok=0; t=sa[4].b; if (t.id!=7) ok=0; t=sfix[1].b; if (t.id!=8) ok=0; end
    $display("fired=%0d ok=%0d", fired, ok);
    $finish;
  end
endmodule
