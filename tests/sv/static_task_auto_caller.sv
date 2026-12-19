// A static task first elaborated from the body of an automatic task or a
// class method (here: called from a fork ... join_none there) keeps its
// arguments and locals static (IEEE 1800-2017 13.3.1): they keep their
// values after the automatic caller has returned.
package p;
  task ft(string path, int t, logic [7:0] v);
    int calls;
    calls++;
    #t;
    $display("[%0t] %s t=%0d v=%h calls=%0d", $time, path, t, v, calls);
  endtask
endpackage

module top;
  import p::*;
  task automatic run(string s);
    fork ft({s, ".x"}, 5, 8'h99); join_none
    #1;
  endtask
  class c;
    task go();
      fork ft("from class", 3, 8'h42); join_none
    endtask
  endclass
  initial begin
    c o = new;
    run("auto");
    #10;
    o.go();
    #10;
  end
endmodule
