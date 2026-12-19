// Pattern matching (IEEE 1800-2017 12.6): case/casez/casex ... matches,
// if ... matches, conditional expressions, &&& guards, pattern variables
// scoped to their item, the examples of 12.6.1 - 12.6.3.
module top;
  typedef union tagged {
    struct {
      bit [4:0] reg1, reg2, regd;
    } Add;
    union tagged {
      bit [9:0] JmpU;
      struct {
        bit [1:0] cc;
        bit [9:0] addr;
      } JmpC;
    } Jmp;
  } Instr;
  typedef union tagged { void Invalid; int Valid; } VInt;
  typedef struct { bit [3:0] a; bit [3:0] b; } Pair;
  Instr instr;
  int rf [0:31];
  int pc;
  int v = 1000;
  VInt vi;
  Pair pr;
  bit [7:0] bits;

  task automatic exec1;
    // 12.6.1, first example
    case (instr) matches
      tagged Add '{.r1, .r2, .rd} &&& (rd != 0) : rf[rd] = rf[r1] + rf[r2];
      tagged Jmp .j : case (j) matches
          tagged JmpU .a : pc = pc + a;
          tagged JmpC '{.c, .a}: if (rf[c] != 0) pc = a;
        endcase
    endcase
  endtask

  task automatic exec2;
    // 12.6.1, second example (constant pattern, wildcards, nesting)
    case (instr) matches
      tagged Add '{.*, .*, 0} : $display("no-op");
      tagged Add '{.r1, .r2, .rd} : rf[rd] = rf[r1] + rf[r2];
      tagged Jmp (tagged JmpU .a) : pc = pc + a;
      tagged Jmp (tagged JmpC '{.c, .a}) : if (rf[c] != 0) pc = a;
    endcase
  endtask

  function automatic string show(VInt x);
    return x matches tagged Valid .n ? $sformatf("valid %0d", n) : "invalid";
  endfunction

  initial begin
    foreach (rf[i]) rf[i] = i * 10;
    pc = 0;
    instr = tagged Add '{1, 2, 3};      exec1; $display("rf[3]=%0d pc=%0d", rf[3], pc);
    instr = tagged Add '{1, 2, 0};      exec1; $display("rf[0]=%0d pc=%0d", rf[0], pc);
    instr = tagged Jmp (tagged JmpU 7); exec1; $display("pc=%0d", pc);
    instr = tagged Jmp (tagged JmpC '{0, 99}); exec1; $display("pc=%0d", pc);
    instr = tagged Jmp (tagged JmpC '{1, 99}); exec1; $display("pc=%0d", pc);
    instr = tagged Add '{4, 5, 0};      exec2;
    instr = tagged Add '{4, 5, 6};      exec2; $display("rf[6]=%0d", rf[6]);
    instr = tagged Jmp (tagged JmpU 1); exec2; $display("pc=%0d", pc);
    instr = tagged Jmp (tagged JmpC '{cc:2, addr:50}); exec2; $display("pc=%0d", pc);

    // 12.6.2: if ... matches, &&& with a second pattern match
    if (instr matches (tagged Jmp (tagged JmpC '{cc:.c, addr:.a})))
      $display("c=%0d a=%0d", c, a);
    else
      $display("not JmpC");
    if (instr matches (tagged Jmp .j) &&& j matches (tagged JmpC '{cc:.c, addr:.a}) &&& a > 40)
      $display("j=%p c=%0d a=%0d", j, c, a);
    instr = tagged Add '{1, 1, 1};
    if (instr matches (tagged Jmp .j)) $display("jump"); else $display("not a jump");

    // 12.6.3: conditional expressions
    pc = instr matches tagged Add '{.x, .*, .z} ? x + z : -1;
    $display("pc=%0d", pc);
    pc = instr matches tagged Jmp .* ? 1 : 2;
    $display("pc=%0d", pc);

    // a pattern variable hides an outer name in its item only
    vi = tagged Valid 5;
    if (vi matches tagged Valid .v) $display("inner v=%0d", v);
    $display("outer v=%0d", v);
    case (vi) matches
      tagged Valid .v &&& v > 10: $display("big %0d", v);
      tagged Valid .v: $display("small %0d", v);
      default: $display("none");
    endcase
    vi = tagged Invalid;
    case (vi) matches
      tagged Valid .v: $display("valid %0d", v);
      default: $display("default, v=%0d", v);
    endcase
    $display("%s / %s", show(vi), show(tagged Valid 12));

    // plain values, struct patterns by name, guards without patterns
    pr = '{4'h3, 4'h9};
    case (pr) matches
      '{a: 4'h3, b: .y} &&& y < 5: $display("a=3, small b %0d", y);
      '{a: 4'h3, b: .y}: $display("a=3, b=%0d", y);
    endcase
    bits = 8'b1010_0110;
    casez (bits) matches
      8'b1?1?_0??1 : $display("casez 1");
      8'b1?1?_?11? : $display("casez 2");
    endcase
    casex (bits) matches
      8'b0xxx_xxxx : $display("casex 1");
      8'bxx1x_xxx0 : $display("casex 2");
    endcase
    unique case (bits) matches
      8'ha6: $display("unique a6");
      default: $display("unique default");
    endcase
    priority case (vi) matches
      tagged Invalid: $display("priority invalid");
      tagged Valid .*: $display("priority valid");
    endcase
    if (bits[1] &&& bits[2]) $display("&&& alone");
    pc = (bits[0] &&& bits[1]) ? 1 : 0;
    $display("pc=%0d", pc);
  end
endmodule
