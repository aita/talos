// unique / unique0 / priority if and case (IEEE 1800-2017 12.4.2, 12.5.3,
// 12.6.1): violations are reported as deferred warnings that mature in
// the Observed region (12.4.2.1); a glitch (the process running the
// statement again in the same time step) flushes the pending report
module top;
  logic [1:0] a, b;
  logic [3:0] y;
  typedef union tagged { void None; int Val; } opt_t;
  opt_t o;

  // glitch: a and b change one after the other in the same time step;
  // only the settled values are checked
  always_comb begin
    unique if (a == b) y = 1;
    else if (a == 2'd3) y = 2;
  end

  function automatic int f(int v);
    priority case (v)
      1: return 10;
      2: return 20;
    endcase
    return 0;
  endfunction

  initial begin
    a = 0; b = 0;
    #1 a = 1; #0 b = 1;         // glitch: a == 1, b == 0 is never reported
    #1 a = 3; b = 3;            // both conditions true: violation
    #1 a = 2; b = 1;            // no condition true, no else: violation
    #1;
    unique0 if (a == 2) $display("u0 a");
    else if (b == 1) $display("u0 b");      // overlap: violation
    unique0 if (a == 0) $display("never");  // no violation (unique0)
    #1;
    unique case (a) inside
      [0:2]: $display("low");
      2: $display("two");                   // overlap
    endcase
    priority casez (a)
      2'b1?: $display("1?");
      2'b?0: $display("?0");                // overlap allowed for priority
    endcase
    unique0 case (b)
      0: ;
    endcase                                 // no match: fine for unique0
    unique case (b)
      0: ;
      default: $display("default");         // no violation with default
    endcase
    #1 $display("f=%0d %0d", f(2), f(5));
    #1;
    o = tagged Val 5;
    unique case (o) matches
      tagged Val .v &&& (v > 1): $display("val %0d", v);
      tagged Val .v: $display("also %0d", v);
    endcase
    o = tagged None;
    priority case (o) matches
      tagged Val .v: $display("val");
    endcase
    #1;
    // the unique and priority checks are assertions of the types 32, 64
    // and 128 for the assertion control tasks
    $assertcontrol(4, 32 + 128);            // off: unique and priority
    unique if (a == 2) ; else if (a == 2) ;
    priority if (a == 0) ;
    unique0 if (a == 2) ; else if (a == 2) ;  // still on
    $assertoff;                             // types 1..8 only
    #1 unique0 if (a == 2) ; else if (a == 2) ;
    $assertcontrol(3, 255);
    priority if (a == 0) ;
    #1 $display("done");
  end
endmodule
