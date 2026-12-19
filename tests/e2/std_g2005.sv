// -g2005 (see std_g2005.args): SystemVerilog keywords used as identifiers
module interface (input wire do, output wire break);
  assign break = ~do;
endmodule

module t;
  reg [7:0] bit, int, byte, string, final, ref, type, this, new, soft, rand;
  integer sequence, property, assert, cover, global, unique, priority, implements, let;
  reg do;
  wire break;
  interface program (.do(do), .break(break));

  function [7:0] class;
    input [7:0] with;
    class = with + 1;
  endfunction

  task final_task;
    input [7:0] return;
    $display("return=%0d", return);
  endtask

  initial begin
    bit = 2; int = 3; byte = 4; string = 5; final = 6; ref = 7; type = 8;
    this = 9; new = 10; soft = 11; rand = 12;
    sequence = 13; property = 14; assert = 15; cover = 16; global = 17; unique = 18;
    priority = 19; implements = 20; let = 21;
    do = 0;
    #1;
    $display("%0d %0d %0d %0d %0d %0d %0d", bit, int, byte, string, final, ref, type);
    $display("%0d %0d %0d %0d", this, new, soft, rand);
    $display("%0d %0d %0d %0d %0d %0d %0d %0d %0d", sequence, property, assert, cover, global, unique, priority, implements, let);
    $display("class=%0d break=%b", class(41), break);
    final_task(new + this);
  end
endmodule
