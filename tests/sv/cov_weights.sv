// talos-flags: --coverage
// Functional coverage: type_option.weight / type_option.goal / option.goal,
// covergroup types of the same name in different modules, a runtime
// type_option assignment, and @@(end f) sampling on an early return.
//
// Hand-derived values:
//  ma::cg  (type weight 3, type goal 40): samples x = 0, 1 -> 2/4 = 50%
//  mb::cg  points p1 (type weight 3) 1/4 = 25%, p2 (type weight 1) 1/2 = 50%
//          instance coverage (option.weight 1, 1) = 37.5%
//          type coverage (type_option.weight 3, 1) = (75 + 50) / 4 = 31.25%
//  ge      (@@(end f), type weight 2): f is called with q = 1 and q = 2 and
//          returns early both times -> 2/3 bins = 66.67%
//  gz      type_option.weight set to 0 at run time: not counted
//  total   (3*50 + 1*31.25 + 2*66.67) / 6 = 52.43%
module ma(input bit [1:0] x);
  covergroup cg;
    type_option.weight = 3;
    type_option.goal = 40;
    cp: coverpoint x { bins b[] = {[0:3]}; }
  endgroup
  cg c = new;
  task run;
    c.sample();
  endtask
endmodule

module mb(input bit [1:0] y, input bit z);
  covergroup cg;
    option.goal = 90;
    option.per_instance = 1;
    p1: coverpoint y { bins b[] = {[0:3]}; type_option.weight = 3; }
    p2: coverpoint z { bins b[] = {[0:1]}; type_option.weight = 1; type_option.goal = 50; }
  endgroup
  cg c = new;
  task run;
    c.sample();
  endtask
endmodule

module top;
  bit [1:0] x, y;
  bit z;
  int q;
  ma ua(x);
  mb ub(y, z);

  function int f(int a);
    if (a > 5) return 1;
    if (a > 0) return 2;
    return 0;
  endfunction

  covergroup ge @@(end f);
    type_option.weight = 2;
    coverpoint q { bins b[] = {1, 2, 3}; }
  endgroup
  covergroup gz;
    coverpoint q { bins b[] = {[0:7]}; }
  endgroup
  ge e = new;
  gz g = new;
  int r;

  initial begin
    g.type_option.weight = 0;
    x = 0; #1 ua.run();
    x = 1; #1 ua.run();
    y = 0; z = 0; #1 ub.run();
    q = 1; r = f(7);
    q = 2; r = f(1);
    $display("ma %0.2f mb %0.2f %0.2f", ua.c.get_coverage(), ub.c.get_coverage(), ub.c.get_inst_coverage()); // 50.00 31.25 37.50
    $display("ge %0.2f gz %0.2f", e.get_coverage(), g.get_coverage()); // 66.67 0.00
    $display("total %0.2f", $get_coverage()); // 52.43
  end
endmodule
