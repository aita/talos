// garbage collection: object churn through a bounded mailbox between two
// threads, churn in a timing-free loop and in a loop of a static process,
// and unreachable cycles are collected (handles are reused, so the heap
// stays small: the slot of a new handle, its low 32 bits, is a small number)
class Txn;
  int id;
  bit [7:0] payload[$];
  Txn peer;
  function new(int i);
    id = i;
    payload = '{i[7:0], i[15:8]};
  endfunction
endclass

module top;
  mailbox #(Txn) mbx = new(4);
  int sum_put, sum_got, n_got;
  longint hv;
  Txn keep, t;
  bit clk;
  int ticks;

  initial begin
    // producer: every object is dropped by the consumer
    for (int i = 0; i < 100000; i++) begin
      Txn x;
      x = new(i);
      sum_put += x.id + x.payload[0];
      mbx.put(x);
    end
  end

  initial begin
    Txn r;
    repeat (100000) begin
      mbx.get(r);
      sum_got += r.id + r.payload[0];
      n_got++;
    end
    $display("mailbox churn: got %0d, sums match %0d", n_got, sum_put == sum_got);
    // unreachable cycles, created in a timing-free loop
    keep = new(-1);
    for (int i = 0; i < 300000; i++) begin
      Txn a, b;
      a = new(i);
      b = new(i + 1);
      a.peer = b;
      b.peer = a;
    end
    t = new(0);
    hv = t;
    $display("cycles collected: %0d, kept object intact: %0d", hv[31:0] < 100000, keep.id == -1 && keep.payload.size() == 2);
    // churn in a static process run at each clock edge
    repeat (200) #1 clk = ~clk;
    t = new(0);
    hv = t;
    $display("static process churn: ticks %0d, collected: %0d", ticks, hv[31:0] < 100000);
    $finish;
  end

  always @(posedge clk) begin
    for (int i = 0; i < 2000; i++) begin
      Txn y;
      y = new(i);
      y.peer = y;
    end
    ticks++;
  end
endmodule
