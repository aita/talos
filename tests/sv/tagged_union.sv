// Tagged unions (IEEE 1800-2017 7.3.2, 11.9): tagged expressions, member
// access, the packed layout (tag in the most significant bits, the member
// value right-justified), $bits, %p, $typename, whole-value assignment and
// comparison.
module top;
  typedef union tagged {
    void Invalid;
    int Valid;
  } VInt;
  // the 7.3.2 example, packed: 1 tag bit + max(15, 1 + 12) = 16 bits
  typedef union tagged packed {
    struct packed { bit [4:0] reg1, reg2, regd; } Add;
    union tagged packed {
      bit [9:0] JmpU;
      struct packed { bit [1:0] cc; bit [9:0] addr; } JmpC;
    } Jmp;
  } Instr;
  // three members: two tag bits
  typedef union tagged packed { bit [3:0] A; bit [1:0] B; void C; } U3;
  // one member: no tag bits
  typedef union tagged packed { bit [5:0] Only; } U1;
  typedef union tagged { shortint signed S; byte unsigned U; } SU;
  union tagged packed { bit [6:0] v1; bit [6:0] v2; } un;
  VInt vi1, vi2;
  VInt vi3 = tagged Valid -5;
  Instr p;
  U3 u3;
  U1 u1;
  SU su;
  initial begin
    vi1 = tagged Valid (23 + 34);
    vi2 = tagged Valid (123 + vi1.Valid);
    $display("%0d %0d %0d", vi1.Valid, vi2.Valid, vi3.Valid);
    vi1 = tagged Invalid;
    $display("%p | %p", vi1, vi2);
    $display("%0d %0d %0d %0d %0d", $bits(Instr), $bits(p), $bits(U3), $bits(U1), $bits(un));
    un = tagged v2 (10);
    $display("%b", un);
    un = tagged v1 (85);
    $display("%b", un);
    p = tagged Add '{5'd1, 5'd2, 5'd3};
    $display("%b %p", p, p);
    p = tagged Jmp (tagged JmpU 10'h155);
    $display("%b %p", p, p);
    p = tagged Jmp (tagged JmpC '{cc: 2, addr: 83});
    $display("%b %p", p, p);
    $display("%0d %0d", p.Jmp.JmpC.cc, p.Jmp.JmpC.addr);
    u3 = tagged A 4'hf;  $display("%b", u3);
    u3 = tagged B 2'b10; $display("%b", u3);
    u3 = tagged C;       $display("%b %p", u3, u3);
    u1 = tagged Only 6'h2a; $display("%b %0d %p", u1, u1.Only, u1);
    su = tagged S -300; $display("%0d %p", su.S, su);
    su = tagged U 200;  $display("%0d %p", su.U, su);
    // whole tagged unions: assignment and comparison
    vi1 = vi2;
    $display("%0d %0d %0d", vi1 == vi2, vi1 != vi3, vi3 == tagged Valid -5);
    vi1 = tagged Invalid;
    $display("%0d %0d", vi1 == tagged Invalid, vi1 == vi2);
    // writing the current member
    vi2.Valid = 7;
    vi2.Valid += 1;
    $display("%p", vi2);
    p.Jmp.JmpC.addr = 10'd5;
    $display("%p", p);
    // ?: with tagged operands takes the type of the target
    vi1 = vi2.Valid > 5 ? tagged Valid 1 : tagged Invalid;
    vi3 = vi2.Valid > 9 ? tagged Valid 1 : tagged Invalid;
    $display("%p %p", vi1, vi3);
    $display("%s", $typename(vi1));
    $display("%s", $typename(u3));
  end
endmodule
