// valid counterparts of the zero-time rules for functions and final
// procedures (IEEE 1800-2017 9.2.3, 13.4, 13.4.4): a function may hold
// nonblocking assignments, event triggers and fork-join_none blocks whose
// processes delay or call tasks; a final procedure may call functions
module top;
  reg [3:0] q = 0;
  event ev;
  task automatic later(input int d);
    #d $display("%0t task after %0d", $time, d);
  endtask
  function automatic int f(input int v);
    q <= v;
    -> ev;
    fork
      begin
        #5 $display("%0t forked q=%0d", $time, q);
        later(2);
      end
    join_none
    return v + 1;
  endfunction
  function int sum(input int a, b);
    return a + b;
  endfunction
  initial begin
    $display("%0t f=%0d q=%0d", $time, f(3), q);
    #1 $display("%0t q=%0d", $time, q);
  end
  final $display("final %0d", sum(q, 1));
endmodule
