// $readmemh / $readmemb / $writememh with a memory named by a hierarchical
// name (a memory of a submodule, as test benches load firmware), a file
// name held in a variable, and real delays in exponent form (`#1e3`)
`timescale 1ns/1ps
module ram;
  reg [15:0] mem [0:7];
  reg [3:0] nib [1:4];
endmodule

module top;
  ram u_ram();
  reg [8*64:1] fname;
  integer i;
  initial begin
    fname = "tests/e1/readmem_hier.mem";
    $readmemh(fname, u_ram.mem);
    $readmemb("tests/e1/readmem_hier_b.mem", top.u_ram.nib, 2);
    #1e3;
    for (i = 0; i < 8; i = i + 1) $display("mem[%0d]=%h", i, u_ram.mem[i]);
    for (i = 1; i <= 4; i = i + 1) $display("nib[%0d]=%b", i, u_ram.nib[i]);
    $display("t=%0t", $realtime);
    #2.5e1 $display("t=%0t", $realtime);
    u_ram.mem[1] = 16'h5a5a;
    $writememh("tests/e1/readmem_hier_w.dat", u_ram.mem, 0, 2);
    $readmemh("tests/e1/readmem_hier_w.dat", u_ram.mem, 5, 7);
    for (i = 5; i < 8; i = i + 1) $display("mem[%0d]=%h", i, u_ram.mem[i]);
  end
endmodule
