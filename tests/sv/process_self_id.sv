// process::self() must return the same handle for the same process,
// and distinct handles for distinct processes.
module top;
  process a, b, c;
  task automatic child();
    c = process::self();
  endtask
  initial begin
    a = process::self();
    b = process::self();
    $display("same=%0d", a == b);
    fork child(); join
    $display("child differs=%0d", a != c);
    $display("status running=%0d", a.status() == process::RUNNING);
    $finish;
  end
endmodule
