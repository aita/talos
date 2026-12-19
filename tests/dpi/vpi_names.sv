// talos-only: VPI routines called from DPI-C code (vpi_user.h and
// sv_vpi_user.h of contrib/dpi): vpi_handle_by_name with part selects
// ([l:r], [b+:w], [b-:w]) of vectors and of array elements, package members
// (pkg::name), $root.; values, writes, force / release (the value after a
// release comes back in value_p) and value changes of part selects.
package pk;
  parameter int W = 12;
  int pv = 5;
endpackage

module m;
  logic [7:0] r = 8'ha5;
  logic [0:7] q = 8'h3c;
  logic [3:0] mem [0:3];
  wire [7:0] w = r;
  initial foreach (mem[i]) mem[i] = 4'(i + 1);
endmodule

module top;
  import "DPI-C" context function void probe(string name);
  import "DPI-C" context function void put(string name, string hex, int flag);
  import "DPI-C" context function void watch(string name);
  m u();
  initial begin
    #1;
    probe("pk::W");
    probe("pk::pv");
    probe("$root.top.u.r");
    probe("top.u.r[7:4]");
    probe("top.u.r[2+:4]");
    probe("top.u.r[5-:2]");
    probe("top.u.q[0:3]");
    probe("top.u.q[2+:3]");
    probe("top.u.mem[2][3:1]");
    probe("top.u.w[7:4]");
    probe("top.u.r[4:7]");
    probe("top.u.r[8:4]");
    probe("top.u.q[3:0]");
    watch("top.u.r[7:4]");
    put("top.u.r[3:0]", "f", 1);
    #1 $display("r=%h", u.r);
    put("top.u.r[7:4]", "3", 1);
    #1 $display("r=%h", u.r);
    put("top.u.mem[2][3:2]", "0", 1);
    #1 $display("mem[2]=%h", u.mem[2]);
    put("top.u.w[3:0]", "0", 5);
    u.r = 8'h77;
    #1 $display("w=%h", u.w);
    put("top.u.w[3:0]", "0", 6);
    $display("w=%h", u.w);
  end
endmodule
