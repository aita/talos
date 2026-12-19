// simulation testbench: loads prog.hex (imem) and data.hex (dmem) from the current directory,
// prints MMIO output, reports cycles / instret at halt. The UART is modelled as never busy.
module tb;
  parameter PROG = "prog.hex";
  parameter DATA = "data.hex";
  parameter int MAX_CYCLES = 200_000_000;
  logic clk = 0, rst = 1, halted, out_valid, uart_busy = 0;
  logic [2:0] out_kind; logic [31:0] out_data, instret;
  logic [31:0] cycles = 0;
  mips_cpu #(.IMEM_WORDS(16384), .DMEM_WORDS(16384), .IMEM_FILE(PROG), .DMEM_FILE(DATA)) cpu(.*);
  always #1 clk = ~clk;
  always @(posedge clk) begin
    cycles <= cycles + 1;
    if (out_valid) begin
      case (out_kind)
        3'd0: $display("%0d", $signed(out_data));
        3'd1, 3'd4: $write("%c", out_data[7:0]);
        3'd2: begin
          $display("halt: cycles=%0d instret=%0d", cycles, instret);
          $finish;
        end
        default: ;
      endcase
    end
    if (cycles == MAX_CYCLES) begin $display("timeout"); $finish; end
  end
  initial #6 rst = 0;   // release between clock edges (posedges at odd times)
endmodule
